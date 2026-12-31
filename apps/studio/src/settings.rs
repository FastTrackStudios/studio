//! Settings: one surface, its sections down the left and the chosen one's
//! page beside them, hosted as each platform hosts a settings surface: a
//! window of its own on the desktop, a drawer on a phone, a dialog on the
//! web (the owner, 2026-12-15). Audio is the first section: the output and
//! input devices, the rate and the buffer.
//!
//! ⌘, opens it on the section it last showed; ⌘⇧, and the audio icon on
//! Audio.
//!
//! The desktop's window is an app-shell pop-out, a document of its own, so
//! it can't read the main window's signals. It reads the engine through the
//! window's hub instead ([`Source`], handed over as the window opens), on the
//! same thread, as the main window's status icons do.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

mod looks;
mod machine;
mod pages;
mod teams;
use actions::Request;
use audio_device::SYSTEM_DEFAULT;
use dioxus::prelude::*;
pub use looks::Installed;
use machine::Apply;
pub(crate) use machine::ExportWarning;
pub(crate) use machine::{serve, zoom};
use serde_json::json;
use session::Author;

use crate::status_icons::{AudioChange, Reading};

/// The pop-out's id: one settings window, whoever opens it.
pub const WINDOW: &str = "settings";

/// A section of Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    General,
    Recording,
    Keyboard,
    Devices,
    Export,
    Plugins,
    Appearance,
    Audio,
    Midi,
    /// How the arrangement zooms and what follows the pointer (REAPER's
    /// Zoom/Scroll/Offset, Logic's), and how often the meters move.
    Editing,
    /// Whether the app sends usage and crash reports (docs/telemetry.md).
    Privacy,
}

impl Section {
    /// Every section, in the order the list shows them.
    pub const ALL: [Section; 11] = [
        Section::General,
        Section::Audio,
        Section::Midi,
        Section::Recording,
        Section::Editing,
        Section::Keyboard,
        Section::Appearance,
        Section::Plugins,
        Section::Export,
        Section::Devices,
        Section::Privacy,
    ];

    fn name(self) -> &'static str {
        match self {
            Section::Appearance => "Appearance",
            Section::Plugins => "Plug-ins",
            Section::General => "General",
            Section::Devices => "Devices & Sharing",
            Section::Keyboard => "Keyboard & Mouse",
            Section::Export => "Export",
            Section::Audio => "Audio",
            Section::Midi => "MIDI",
            Section::Recording => "Recording",
            Section::Editing => "Editing",
            Section::Privacy => "Privacy",
        }
    }
}

/// The window's own view settings Settings changes: shared cells, as it may
/// be another window (read by the arrangement as it zooms and draws).
#[derive(Clone)]
pub struct View {
    pub engine: Option<std::sync::Arc<studio_engine::Engine>>,
    pub zooming: timeline_view_model::tools::ZoomingCell,
    pub pointer_line: Rc<Cell<bool>>,
    /// How many times a second the meters are read, Hz.
    pub meter_hz: Rc<Cell<u32>>,
    pub looks: Installed,
    pub command: Rc<Cell<Option<key_bindings::Command>>>,
}

impl PartialEq for View {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.zooming.0, &other.zooming.0)
            && Rc::ptr_eq(&self.pointer_line, &other.pointer_line)
            && Rc::ptr_eq(&self.meter_hz, &other.meter_hz)
    }
}

/// Where Settings reads the engine and runs its changes: the window's hub
/// and the person it acts as.
#[derive(Clone)]
pub struct Source {
    pub hub: Rc<RefCell<crate::hub::Hub>>,
    pub by: Author,
    pub zooming: timeline_view_model::tools::ZoomingCell,
    pub pointer_line: Rc<Cell<bool>>,
    pub meter_hz: Rc<Cell<u32>>,
    pub looks: Installed,
    pub command: Rc<Cell<Option<key_bindings::Command>>>,
}

impl Source {
    /// The audio as it is now.
    pub fn reading(&self) -> Reading {
        let hub = self.hub.borrow();
        let engine = hub.engine();
        Reading {
            outputs: engine.output_devices(),
            inputs: engine.input_devices(),
            ..crate::status_icons::reading(engine, Vec::new())
        }
    }

    /// `change` run on the engine. A refusal is said on the span; the
    /// page shows what the engine has after it either way.
    pub fn change(&self, change: AudioChange) {
        let action = change.action();
        let done = self.hub.borrow().engine().run(Request { by: self.by, action });
        if let Err(why) = done {
            tracing::warn!(%why, "settings: the audio change was refused");
        }
    }
}

thread_local! {
    // layout:allow(static) what the settings window reads and the section it opens on, handed over by the main window as it opens it (a pop-out's root takes no props)
    static SOURCE: RefCell<Option<(Source, Section)>> = const { RefCell::new(None) };
    // layout:allow(static) the section Settings last showed, for ⌘, to open on again (this run's; not kept)
    static LAST: Cell<Section> = const { Cell::new(Section::Audio) };
}

/// The section Settings last showed: where ⌘, opens it.
pub fn last() -> Section {
    LAST.with(Cell::get)
}

/// Hand `source` to the settings window that opens next, open on `section`.
pub fn hand_over(source: Source, section: Section) {
    SOURCE.with(|slot| *slot.borrow_mut() = Some((source, section)));
}

// ── Look ────────────────────────────────────────────────────────────────

const FONT: &str = "-apple-system, 'SF Pro Text', system-ui, 'Segoe UI', Roboto, 'Helvetica Neue', sans-serif";
const GROUND: &str = "#111214";
const SIDEBAR: &str = "#16171a";
const CARD: &str = "#1b1c20";
const RULE: &str = "#2a2c31";
const TEXT: &str = "#e8e9ec";
const DIM: &str = "#8b9099";
const FAINT: &str = "#969eab";
const BUTTON: &str = "background:#292e37;color:#e9edf3;border:1px solid #404650;border-radius:6px;padding:6px 10px;margin:3px 6px 3px 0;cursor:pointer;font-size:13px;";
const INPUT: &str =
    "background:#101216;color:#f3f5f8;border:1px solid #363c46;border-radius:6px;padding:7px 9px;min-width:0;flex:1;font-size:13px;";
const RAISED: &str = "#26282d";
const ACCENT: &str = "#3b82f6";
const GOOD: &str = "#22c55e";
const WARN: &str = "#f59e0b";
const BAD: &str = "#ef4444";

/// The title strip's height: room for the window's lights, and its grip.
const STRIP_H: u32 = 38;

/// How often an open page looks at the engine again, ms.
const LOOK_MS: u64 = 1000;

// ── The window ──────────────────────────────────────────────────────────

/// The settings window's root (the pop-out with id [`WINDOW`]).
#[component]
pub fn SettingsWindow() -> Element {
    // Taken as it mounts: a hot-patch's code has its own, empty `SOURCE`.
    let source = use_hook(|| SOURCE.with(|slot| slot.borrow().clone()));
    // Its dropdowns, the platform's own menus (a Mac's).
    #[cfg(feature = "window")]
    crate::menus::use_native_menus(app_shell::WindowId::new(WINDOW));
    let Some((source, section)) = source else {
        return rsx! { div { style: "position:absolute; inset:0; padding:{STRIP_H}px 24px; font-family:{FONT}; color:{DIM}; background:{GROUND};", "Press ⌘, in the session's window to open Settings again." } };
    };
    let reading = source.clone();
    let read = use_callback(move |()| reading.reading());
    let view = View {
        engine: Some(source.hub.borrow().engine().clone()),
        command: source.command.clone(),
        zooming: source.zooming.clone(),
        pointer_line: source.pointer_line.clone(),
        meter_hz: source.meter_hz.clone(),
        looks: source.looks.clone(),
    };
    let on_audio = move |change: AudioChange| source.change(change);
    #[cfg(feature = "window")]
    let windows: Option<app_shell::ui::Windows> = try_use_context();
    let close = use_callback(move |()| {
        #[cfg(feature = "window")]
        if let Some(windows) = &windows {
            windows.0.close(&app_shell::WindowId::new(WINDOW));
        }
    });
    // Its cross, Escape and Ctrl+W close the window; a field and an open
    // list take their Escape first.
    let onkeydown = move |event: KeyboardEvent| {
        if closes(&event.key(), event.modifiers()) {
            event.prevent_default();
            close.call(());
        }
    };
    rsx! {
        div {
            style: "position:absolute; inset:0; display:flex; flex-direction:column; background:{GROUND}; font-family:{FONT}; overflow:hidden; outline:none;",
            tabindex: "0",
            onmounted: move |event: MountedEvent| async move {
                let _ = event.set_focus(true).await;
            },
            onkeydown,
            theme::current::Accent {}
            window_parts::Parts {}
            TitleStrip { onclose: close }
            div { style: "flex:1 1 0; min-height:0; display:flex;",
                Settings { read, on_audio, section, view }
            }
            crate::tips::Tips {}
        }
    }
}

/// A key that closes the window: Escape, or Ctrl+W (⌘W on a Mac).
fn closes(key: &Key, held: Modifiers) -> bool {
    match key {
        Key::Named(NamedKey::Escape) => true,
        Key::Character(typed) => typed.eq_ignore_ascii_case("w") && (held.ctrl() || held.meta()),
        _ => false,
    }
}

/// A Mac draws its own lights on the window; elsewhere it has no frame, and
/// the strip has the cross.
const CROSS: bool = cfg!(all(feature = "window", not(target_os = "macos")));

/// The strip along the window's top: its lights' room, its title, a grip
/// that moves the window (a double press zooms it) and its cross.
#[component]
fn TitleStrip(onclose: EventHandler<()>) -> Element {
    // As wide as the cross's own place: the title stays in the middle.
    let left = if CROSS { 36 } else { 0 };
    let title = rsx! {
        div { style: "flex:1 1 0; min-width:0; height:{STRIP_H}px; display:flex; align-items:center; justify-content:center; \
                      font-size:13px; font-weight:600; color:{DIM};",
            "Settings"
        }
    };
    let style = format!("flex:1 1 0; min-width:0; height:{STRIP_H}px; display:flex; padding-left:{left}px; box-sizing:border-box;");
    #[cfg(feature = "window")]
    let grip = rsx! { app_shell::ui::DragArea { style, {title} } };
    #[cfg(not(feature = "window"))]
    let grip = rsx! { div { style, {title} } };
    rsx! {
        div { style: "flex:none; height:{STRIP_H}px; display:flex; align-items:center; border-bottom:1px solid {RULE}; background:{SIDEBAR};",
            {grip}
            if CROSS {
                div { "data-settings-close": "", style: "flex:none; width:36px; display:flex; justify-content:center;",
                    window_parts::Close { onpress: onclose }
                }
            }
        }
    }
}

/// Settings: the sections, and the chosen one's page.
#[component]
pub fn Settings(
    read: Callback<(), Reading>,
    on_audio: EventHandler<AudioChange>,
    section: Section,
    view: View,
    /// Closed from inside, where no window's own button does it.
    #[props(default)]
    on_close: Option<EventHandler<()>>,
) -> Element {
    let mut narrow = use_signal(|| cfg!(feature = "phone"));
    let mut stacked = use_signal(|| false);
    use_context_provider(|| Stacked(stacked));
    let mut browsing = use_signal(|| false);
    let menu = narrow() && browsing();
    let stack = if narrow() { "column" } else { "row" };
    let nav = if narrow() {
        "flex-direction:column;max-height:100%;overflow-y:auto;"
    } else {
        "width:196px;flex-direction:column;overflow-y:auto;"
    };
    let mut chosen = use_signal(|| section);
    let mut search = use_signal(String::new);
    use_context_provider(|| view.clone());
    use_context_provider(|| Search(search));
    let mut problem = use_signal(String::new);
    let mut prefs = use_signal(|| view.engine.as_ref().map(|e| e.device_settings()).unwrap_or_default());
    let device = view.engine.clone();
    let changed = view.looks.changed.clone();
    let apply = use_callback(move |args: serde_json::Value| {
        if let Some(engine) = &device {
            problem.set(serve(engine, &args).err().unwrap_or_default());
            prefs.set(engine.device_settings());
            changed.set(true);
        }
    });
    use_context_provider(|| Apply(apply));
    let watching = view.engine.clone();
    let command = view.command.clone();
    let found = matches_for(&search());
    let page = search_page(&search(), &found, chosen());
    let content = if menu { "none" } else { "flex" };
    let mut now = use_signal(|| read.call(()));
    use_future(move || {
        let watching = watching.clone();
        async move {
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(LOOK_MS)).await;
                if let Some(e) = &watching {
                    let settings = e.device_settings();
                    if *prefs.peek() != settings {
                        prefs.set(settings);
                    }
                }
                let fresh = read.call(());
                if *now.peek() != fresh {
                    now.set(fresh);
                }
            }
        }
    });
    let change = move |asked: AudioChange| {
        if let AudioChange::Rate(hz) = asked
            && crate::launch::product() == crate::launch::Product::Session
        {
            apply.call(json!({"sample_rate":hz}));
        } else {
            on_audio.call(asked);
        }
        now.set(read.call(()));
    };
    let hardware = use_callback(change);
    use_context_provider(|| hardware);
    let Popups { open: mut popup, mut root } = use_context_provider(|| Popups {
        open: Signal::new(None),
        root: Signal::new(None),
    });
    rsx! {
        div {
            "data-settings": "",
            onresize:move |e|if let Ok(size)=e.get_content_box_size(){narrow.set(size.width<710.);stacked.set(size.width<475.);},
            style: "position:relative; flex:1 1 0; min-height:0; min-width:0; display:flex;flex-direction:{stack}; color:{TEXT}; font-family:{FONT}; font-size:13px;",
            onmounted: move |event| root.set(Some(event.data())),
            if let Some(open) = popup() {
                components::Menu {
                    rows: open.rows.clone(),
                    left: open.at.0,
                    top: open.at.1,
                    width: open.width,
                    on_pick: move |n: usize| (open.pick)(n),
                    on_close: move |()| popup.set(None),
                }
            }
            nav { style: "flex:none; {nav} padding:10px 8px; border-right:1px solid {RULE}; background:{SIDEBAR}; display:flex; gap:2px;",
                div {style:"display:flex;flex:none;align-items:center;gap:10px;padding:4px;",
                    if narrow() {
                        Press {
                            "data-settings-browse":"",
                            style:BUTTON, aria_expanded:"{menu}",
                            onclick:move |_|browsing.toggle(),
                            if menu {"Back"} else {"Sections"}
                        }
                    }
                    input {style:INPUT,placeholder:"Search settings",value:"{search}",oninput:move|e|{browsing.set(false);search.set(e.value());},onkeydown:move|e|{
                        e.stop_propagation();
                        if e.key().to_string()=="Escape" {search.set(String::new());}
                        if e.key().to_string()=="Enter" {chosen.set(page);LAST.with(|last|last.set(page));}
                    }}
                    if let Some(on_close) = on_close {
                        Press { "data-settings-shut": "", style: "{BUTTON}min-height:44px;margin:0;", onclick: move |()| on_close.call(()), "Done" }
                    }
                }
                if !narrow() || menu {
                for one in found.iter().copied() {
                    {
                        let on = page == one;
                        let (bg, ink) = if on { (RAISED, TEXT) } else { ("transparent", DIM) };
                        rsx! {
                            Press {
                                key: "{one.name()}",
                                "data-settings-section": "{one.name()}",
                                style: "border:0;flex:none;white-space:nowrap;font-size:13px;min-height:36px; display:flex; align-items:center; gap:10px; padding:0 8px; border-radius:7px; cursor:pointer; background:{bg}; color:{ink}; font-weight:500;",
                                onclick: move |_| {
                                    chosen.set(one);
                                    browsing.set(false);
                                    search.set(String::new());
                                    LAST.with(|last| last.set(one));
                                },
                                SectionIcon { section: one, on }
                                "{one.name()}"
                            }
                        }
                    }
                }
                }
            }
            div { style: "flex:1 1 0; min-height:0; min-width:0; display:{content}; flex-direction:column;",
                div {style:"display:flex;align-items:center;min-height:50px;padding:0 18px 0 24px;border-bottom:1px solid {RULE};",
                    h1 {style:"flex:1;font-size:18px;margin:0;","{page.name()}"}
                    if matches!(page,Section::Recording|Section::General|Section::Appearance|Section::Plugins|Section::Editing|Section::Export|Section::Devices|Section::Audio|Section::Midi) {
                        Press {style:BUTTON,onclick:move|_|reset(page,apply,hardware,&now()),"Reset page"}
                    }
                }
                if !problem().is_empty() {div {style:"color:{WARN};padding:8px 24px;","{problem}"}}
                if found.is_empty() {div {style:"padding:24px;color:{DIM};","No matching settings"}}
                else {
                div { key:"{page.name()}",style: "flex:1 1 0; min-height:0; overflow-y:scroll;",
                    div { style: "max-width:720px; padding:16px 24px 24px; display:flex; flex-direction:column; gap:14px;",
                        match page {
                            Section::Recording=>rsx!{pages::Recording{p:prefs().recording,song:now().recording,audio:hardware}},
                            Section::Plugins=>rsx!{machine::Plugins{folders:prefs().plugin_folders}},
                            Section::Appearance=>rsx!{AppearancePage{view:view.clone(),display:prefs().display} looks::Looks{installed:view.looks.clone(),chosen:prefs().effect_looks}},
                            Section::General=>rsx!{pages::Recovery{p:prefs().recovery} machine::General{keep_playing:prefs().transport.keep_playing,home:prefs().open_home,stay:prefs().transport.stop==transport::StopBehaviour::Stay}},
                            Section::Devices=>rsx!{machine::Sharing{} machine::Computers{}},
                            Section::Keyboard=>rsx!{
                                Group {title:"Bindings",
                                    Field {label:"Key set",if prefs().key_bindings.reaper.is_some() {"REAPER"} else {"Session"} }
                                    Field {label:"Keys and mouse",Press {style:BUTTON,onclick:move |_|command.set(Some(key_bindings::Command::ToggleActionList)),"Open Action List…"}}
                                    Note {"Import REAPER keyboard and mouse files in the Action List."}
                                }
                            },
                            Section::Export=>rsx!{
                                pages::Export{p:prefs().export_defaults}
                                Group {title:"Plug-ins",
                                    Field {label:"If a plug-in stops during an export",
                                        Segments {mark:"failure",values:vec![0,1,2],on:Some(prefs().plugin_failure as u32),words:|n:u32|["Warn me","Stop the export","Finish and report"][n as usize].to_owned(),
                                            onpick:move |n:u32|apply.call(json!({"plugin_failure":(["warn","stop","report"][n as usize])}))}
                                    }
                                    Note {"Warn me is the default. Export continues unless you cancel."}
                                }
                            },
                            Section::Audio => rsx! { AudioPage { saved:prefs().output,reading: now(), on_change: change } },
                            Section::Midi => rsx! { MidiPage { reading: now(), on_change: change } },
                            Section::Editing => rsx! { pages::Edits{p:prefs().editing} EditingPage { view: view.clone(), display:prefs().display } },
                            Section::Privacy => rsx! { PrivacyPage {} },
                        }
                    }
                    }
                }
            }
        }
    }
}

/// A section's icon in the list: a rounded tile with its glyph.
#[component]
fn SectionIcon(section: Section, on: bool) -> Element {
    let tile = if on { ACCENT } else { RAISED };
    let ink = if on { "#ffffff" } else { DIM };
    rsx! {
        div { style: "flex:none; width:22px; height:22px; border-radius:6px; background:{tile}; display:flex; align-items:center; justify-content:center;",
            svg { key: "{on}", width: "14", height: "14", view_box: "0 0 16 16", style: "width:14px; height:14px;",
                match section {
                    Section::Recording=>rsx!{circle{cx:"8",cy:"8",r:"5",fill:ink}},
                    Section::General|Section::Keyboard|Section::Devices|Section::Plugins|Section::Appearance|Section::Export=>rsx!{
                        path {d:match section{
                            Section::Appearance=>"M2 13V8m4 5V2m4 11V5m4 8V9",
                            Section::Plugins=>"M5 1v4m6-4v4M3 5h10v3l-4 4v3H7v-3L3 8z",
                            Section::General=>"M2 4h4m3 0h5M2 8h8m3 0h1M2 12h2m3 0h7M7 2v4m4 0v4m-6 0v4",
                            Section::Keyboard=>"M1 3h14v10H1zM4 6h1m2 0h1m2 0h1M5 10h6",
                            Section::Devices=>"M1 2h10v9H1zM3 14h5M10 6h5v8h-5z",
                            _=>"M8 11V1m-4 4 4-4 4 4M2 9v5h12V9"
                        },stroke:ink,stroke_width:"1.4",fill:"none"}
                    },
                    Section::Audio => rsx! {
                        path { d: "M1.5 8h2l1.5-4 2.5 8 2-6 1.5 4 1-2h2.5", fill: "none", stroke: ink, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                    },
                    Section::Midi => rsx! {
                        circle { cx: "8", cy: "8", r: "6", fill: "none", stroke: ink, stroke_width: "1.5" }
                        for (x, y) in [(4.8, 8.0), (5.8, 5.6), (8.0, 4.7), (10.2, 5.6), (11.2, 8.0)] {
                            circle { key: "{x}", cx: "{x}", cy: "{y}", r: "0.9", fill: ink }
                        }
                    },
                    Section::Editing => rsx! {
                        circle { cx: "7", cy: "7", r: "4.2", fill: "none", stroke: ink, stroke_width: "1.5" }
                        path { d: "M10.2 10.2 13.5 13.5M5.2 7h3.6M7 5.2v3.6", fill: "none", stroke: ink, stroke_width: "1.5", stroke_linecap: "round" }
                    },
                    Section::Privacy => rsx! {
                        path { d: "M8 1.8 13 3.7v3.8c0 3.2-2.1 5.5-5 6.7-2.9-1.2-5-3.5-5-6.7V3.7z", fill: "none", stroke: ink, stroke_width: "1.5", stroke_linejoin: "round" }
                    },
                }
            }
        }
    }
}

// ── Editing ─────────────────────────────────────────────────────────────

/// What a zoom of the time holds still, as Segments picks it.
const TIME_CENTERS: [(u32, timeline_view_model::tools::ZoomCenter, &str); 3] = [
    (0, timeline_view_model::tools::ZoomCenter::Pointer, "Pointer"),
    (1, timeline_view_model::tools::ZoomCenter::EditCursor, "Edit cursor"),
    (2, timeline_view_model::tools::ZoomCenter::ViewCenter, "Center"),
];
/// What a zoom of the rows holds still.
const ROWS_CENTERS: [(u32, timeline_view_model::tools::RowsCenter, &str); 3] = [
    (0, timeline_view_model::tools::RowsCenter::UnderPointer, "Under pointer"),
    (1, timeline_view_model::tools::RowsCenter::ViewCenter, "Center"),
    (2, timeline_view_model::tools::RowsCenter::Top, "Top"),
];

/// Editing: how the arrangement zooms (REAPER's horizontal and vertical
/// zoom center, Logic's default: about the pointer; whether a drag at the
/// tracks' edge zooms out, each way, off by default: it scrolls), whether a line
/// follows the pointer, and the meter update rate (REAPER's meter update
/// frequency; ours starts at 60 Hz).
#[component]
fn EditingPage(view: View, display: device_settings::Display) -> Element {
    let apply = use_context::<Apply>().0;
    let now = zoom(display);
    let set_zooming = use_callback(move |next: timeline_view_model::tools::Zooming| {
        view.zooming.0.set(next);
        apply.call(json!({"display":{"time_anchor":next.time as u8,"row_anchor":next.rows as u8,"drag_time":next.drag.time,"drag_rows":next.drag.rows}}));
    });
    let time_on = TIME_CENTERS
        .iter()
        .find(|(_, center, _)| *center == now.time)
        .map(|(code, ..)| *code);
    let rows_on = ROWS_CENTERS
        .iter()
        .find(|(_, center, _)| *center == now.rows)
        .map(|(code, ..)| *code);
    rsx! {
        Group { title: "Zoom",
            Field { label: "Time zooms about",
                Segments {
                    values: TIME_CENTERS.iter().map(|(code, ..)| *code).collect::<Vec<_>>(),
                    on: time_on,
                    mark: "zoom-time",
                    words: |code:u32| TIME_CENTERS.iter().find(|(c, ..)| *c == code).map_or("", |(.., word)| *word).to_string(),
                    onpick: move |code: u32| {
                        if let Some((_, center, _)) = TIME_CENTERS.iter().find(|(c, ..)| *c == code) {
                            set_zooming.call(timeline_view_model::tools::Zooming { time: *center, ..now });
                        }
                    },
                }
            }
            Field { label: "Rows zoom about",
                Segments {
                    values: ROWS_CENTERS.iter().map(|(code, ..)| *code).collect::<Vec<_>>(),
                    on: rows_on,
                    mark: "zoom-rows",
                    words: |code:u32| ROWS_CENTERS.iter().find(|(c, ..)| *c == code).map_or("", |(.., word)| *word).to_string(),
                    onpick: move |code: u32| {
                        if let Some((_, center, _)) = ROWS_CENTERS.iter().find(|(c, ..)| *c == code) {
                            set_zooming.call(timeline_view_model::tools::Zooming { rows: *center, ..now });
                        }
                    },
                }
            }
            Field { label: "Drag zooms horizontally",
                Toggle {
                    on: now.drag.time,
                    mark: "drag-zoom-time",
                    ontoggle: move |time: bool| {

                        set_zooming.call(timeline_view_model::tools::Zooming { drag: timeline_view_model::edge::DragZoom { time, ..now.drag }, ..now });
                    },
                }
            }
            Field { label: "Drag zooms vertically",
                Toggle {
                    on: now.drag.rows,
                    mark: "drag-zoom-rows",
                    ontoggle: move |rows: bool| {

                        set_zooming.call(timeline_view_model::tools::Zooming { drag: timeline_view_model::edge::DragZoom { rows, ..now.drag }, ..now });
                    },
                }
            }
            Note { "At the edge of the view, zoom out instead of scrolling." }
        }
    }
}

#[component]
fn AppearancePage(view: View, display: device_settings::Display) -> Element {
    let apply = use_context::<Apply>().0;
    rsx! {
        Group { title: "Pointer",
            Field { label: "Line at pointer",
                Toggle {
                    on: display.pointer_line,
                    mark: "pointer-line",
                    ontoggle: move |on: bool| {
                        view.pointer_line.set(on); apply.call(json!({"display":{"pointer_line":on}}));
                    },
                }
            }
        }
        Group { title: "Meters",
            Field { label: "Meter update rate",
                Segments {
                    values: mixer_view_model::meters::HZ_CHOICES.to_vec(),
                    on: Some(display.meter_hz),
                    mark: "meter-hz",
                    words: |hz: u32| format!("{hz} Hz"),
                    onpick: move |hz: u32| {
                        let hz = mixer_view_model::meters::rate(hz);
                        view.meter_hz.set(hz);apply.call(json!({"display":{"meter_hz":hz}}));
                    },
                }
            }
            Note { "Meters cannot update faster than the window draws." }
        }
    }
}

// ── Privacy ─────────────────────────────────────────────────────────────

/// Privacy: the telemetry switch, the family's. It reads and keeps this
/// install's choice itself, so it needs nothing of the main window's.
#[component]
fn PrivacyPage() -> Element {
    let telemetry = telemetry_view::use_telemetry();
    rsx! { telemetry_view::TelemetrySettings { telemetry } }
}

// ── Audio ───────────────────────────────────────────────────────────────

/// The rates and buffers offered.
const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
const BUFFERS: [u32; 6] = [32, 64, 128, 256, 512, 1024];

/// A dropdown asked for by a field of a page: the kit's menu, drawn over
/// Settings from its root (a card clips what's in it), under the field.
#[derive(Clone)]
struct Popup {
    /// Which field asked (its chevron points up while it's open).
    mark: &'static str,
    rows: Vec<components::MenuRow>,
    /// Where, in Settings: the field's left and its foot.
    at: (f64, f64),
    width: f64,
    pick: Rc<dyn Fn(usize)>,
}

/// The open dropdown, if one is: the pages ask for it, the root draws it, and
/// a field measures itself against the root.
#[derive(Clone, Copy)]
struct Popups {
    open: Signal<Option<Popup>>,
    root: Signal<Option<Rc<MountedData>>>,
}

/// Which device list is open, if either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listing {
    Output,
    Input,
}

/// The one of `devices` that's open.
fn the_open(devices: &[(String, bool)]) -> Option<String> {
    devices.iter().find(|(_, open)| *open).map(|(name, _)| name.clone())
}

/// Audio, as one form: each setting once, a label and its control, and what
/// it costs (the latency) beside the buffer that sets it.
#[component]
fn AudioPage(saved: audio_device::OutputChoice, reading: Reading, on_change: EventHandler<AudioChange>) -> Element {
    let mut popup = use_context::<Popups>().open;
    let output = the_open(&reading.outputs);
    let input = the_open(&reading.inputs);
    let open_mark = popup().map(|open| open.mark);
    // A field's list, as the kit's menu under it: the one chosen ticked.
    let mut list = move |which: Listing, names: Vec<String>, on: Option<String>, at: (f64, f64, f64)| {
        let mark = match which {
            Listing::Output => "output",
            Listing::Input => "input",
        };
        if popup.peek().as_ref().is_some_and(|open| open.mark == mark) {
            popup.set(None);
            return;
        }
        let rows = if names.is_empty() {
            vec![components::MenuRow::Item {
                label: "No devices".into(),
                checked: false,
                enabled: false,
            }]
        } else {
            names
                .iter()
                .map(|name| components::MenuRow::item(name.clone(), on.as_deref() == Some(name.as_str())))
                .collect()
        };
        let pick: Rc<dyn Fn(usize)> = Rc::new(move |n: usize| {
            if let Some(name) = names.get(n) {
                on_change.call(match which {
                    Listing::Output => AudioChange::Output(name.clone()),
                    Listing::Input => AudioChange::Input(name.clone()),
                });
            }
        });
        popup.set(Some(Popup {
            mark,
            rows,
            at: (at.0, at.1),
            width: at.2,
            pick,
        }));
    };
    let output_shown = output.clone().unwrap_or_else(|| {
        if reading.device.is_empty() || reading.device == "null" {
            "None".to_owned()
        } else {
            reading.device.clone()
        }
    });
    let names = |devices: &[(String, bool)]| -> Vec<String> { devices.iter().map(|(name, _)| name.clone()).collect() };
    let (output_names, input_names) = (names(&reading.outputs), names(&reading.inputs));
    let (dot, state) = running(&reading);
    let guard = reading.guard;
    let preroll = reading.seek_preroll;
    let chase = reading.midi_chase;
    rsx! {
        Group { title: "Devices",
            Field { label:"Audio engine",
                div { "data-audio-status": "{state}", style:"display:flex;align-items:center;gap:8px;color:{DIM};",
                    div { style:"width:8px;height:8px;border-radius:4px;background:{dot};" }
                    "{state}"
                }
            }
            Field { label: "Output",
                Select { value: output_shown, open: open_mark == Some("output"), mark: "output", ontoggle: {
                    let on = output.clone();
                    move |at| list(Listing::Output, output_names.clone(), on.clone(), at)
                } }
            }
            Field { label: "Input",
                Select { value: input.clone().unwrap_or_else(|| "None".to_owned()), open: open_mark == Some("input"), mark: "input", ontoggle: {
                    let on = input.clone();
                    move |at| list(Listing::Input, input_names.clone(), on.clone(), at)
                } }
            }
            Field { label: "Test sound",
                Press { "data-settings-press": "test-sound", style: BUTTON, onclick: move |()| on_change.call(AudioChange::TestSound), "Play left, then right" }
            }
            Field { label: "Input level", InputLevel { access: reading.input_access, on_allow: move |()| on_change.call(AudioChange::AllowInput) } }
            Note {"Changing devices or buffer size restarts audio."}
        }
        Group { title: "Format",
            Field { label: "Sample rate",
                RateField { rate: (saved.sample_rate!=0).then_some(saved.sample_rate).or(reading.rate), onpick: move |hz| on_change.call(AudioChange::Rate(hz)) }
            }
            Note {"Sample rate changes take effect next time Session opens."}
            Field { label: "Buffer size",
                Segments { values: BUFFERS.to_vec(), on: (saved.buffer_size!=0).then_some(saved.buffer_size).or(reading.block), mark: "buffer", words: frames_word, onpick: move |frames| on_change.call(AudioChange::Block(frames)) }
            }
            Field { label: "Latency",
                div { "data-audio-latency": "", style: "display:flex; gap:18px; color:{TEXT}; font-variant-numeric:tabular-nums;",
                    Figure { label: "In", value: ms_word(reading.input_ms) }
                    Figure { label: "Out", value: ms_word(reading.output_ms) }
                    Figure { label: "Round trip", value: ms_word(reading.latency_ms) }
                }
            }
        }
        Group { title: "Monitoring",
            Field { label: "Dim amount",
                Segments { values: vec![6,12,18,20,24,30,40], on: Some(u32::from(saved.monitor.dim_db.unsigned_abs())), mark: "monitor-dim", words: |db|format!("−{db} dB"), onpick: move |db| on_change.call(AudioChange::MonitorDim(-(db as i16))) }
            }
        }
        Group { title: "Buffer Guard",
            Field { label: "Buffer Guard",
                Toggle { on: guard.on, mark: "guard", ontoggle: move |on| on_change.call(AudioChange::Guard(on)) }
            }
            Note { "Monitored tracks keep the low buffer. Depth and block changes apply on restart." }
            Field { label: "Render ahead", dim: !guard.on,
                Segments { values: render_ahead::DEPTHS.to_vec(), on: Some(guard.depth_ms), mark: "guard-depth", words: depth_word, onpick: move |ms| on_change.call(AudioChange::GuardDepth(ms)) }
            }
            Field { label: "Guard block", dim: !guard.on,
                Segments { values: render_ahead::BLOCKS.to_vec(), on: Some(guard.block_frames), mark: "guard-block", words: frames_word, onpick: move |frames| on_change.call(AudioChange::GuardBlock(frames)) }
            }
        }
        Group { title: "Seek pre-roll · this project",
            Field { label: "While playing back",
                Toggle { on: preroll.playback, mark: "seek-preroll", ontoggle: move |on| on_change.call(AudioChange::SeekPrerollPlayback(on)) }
            }
            Note { "Allow instruments to prepare after a jump. Never delays recording." }
            Field { label: "With live input",
                Toggle { on: preroll.live_input, mark: "seek-preroll-live", ontoggle: move |on| on_change.call(AudioChange::SeekPrerollLiveInput(on)) }
            }
            Note { "Also wait when monitoring an armed track." }
            Field { label: "Wait (ms)", dim: !preroll.playback && !preroll.live_input,
                Segments { values: SEEK_PREROLLS.to_vec(), on: Some(preroll.ms), mark: "seek-preroll-ms", words: |ms:u32|ms.to_string(), onpick: move |ms| on_change.call(AudioChange::SeekPrerollLength(ms)) }
            }
        }
        Group { title: "MIDI chase · this project",
            Note { "Starting in the middle sends these as if the song had played from its start." }
            for (what, name, mark) in CHASED {
                Field { label: name,
                    Toggle { on: chase.has(what), mark, ontoggle: move |on| on_change.call(AudioChange::Chase(what, on)) }
                }
            }
        }
    }
}

/// How often the input meter is drawn, ms, and how much of a peak is left
/// at the next: it falls to nothing in about half a second.
const METER_MS: u64 = 50;
const METER_FALL: f32 = 0.7;

/// The open inputs' levels, drawn while the page is; or why there are none.
#[component]
fn InputLevel(access: audio_device::InputAccess, on_allow: EventHandler<()>) -> Element {
    use audio_device::InputAccess;
    let engine = use_context::<View>().engine;
    let mut peaks = use_signal(Vec::<f32>::new);
    use_future(move || {
        let engine = engine.clone();
        async move {
            let Some(engine) = engine else { return };
            loop {
                let next = fallen(&peaks.peek(), engine.take_input_peaks());
                if *peaks.peek() != next {
                    peaks.set(next);
                }
                futures_timer::Delay::new(std::time::Duration::from_millis(METER_MS)).await;
            }
        }
    });
    match access {
        InputAccess::NotAsked => rsx! {
            div { "data-input-access": "not-asked", style: "display:flex;flex-wrap:wrap;align-items:center;gap:4px 10px;line-height:17px;",
                "To record and to hear your input, this app needs the microphone permission. Your computer asks next."
                Press { "data-settings-press": "allow-input", style: BUTTON, onclick: move |()| on_allow.call(()), "Allow input…" }
            }
        },
        InputAccess::Denied => rsx! {
            div { "data-input-access": "denied", style: "line-height:17px;color:{WARN};", {DENIED} }
        },
        InputAccess::Granted => rsx! { Levels { peaks: peaks() } },
    }
}

/// Where the permission is changed once it was refused.
const DENIED: &str = if cfg!(target_os = "ios") {
    "This app may not hear your input. Turn Microphone on for it in the Settings app."
} else {
    "This app may not hear your input. Turn it on in System Settings › Privacy & Security › Microphone, then open this app again."
};

/// The meter's next reading: each channel's new peak, or its last one falling.
fn fallen(before: &[f32], now: Vec<f32>) -> Vec<f32> {
    now.into_iter()
        .enumerate()
        .map(|(channel, peak)| {
            let left = before.get(channel).copied().unwrap_or(0.0) * METER_FALL;
            let peak = peak.max(left);
            // Under −70 dB: nothing.
            if peak < 0.0003 { 0.0 } else { peak }
        })
        .collect()
}

/// How full a meter is at `peak`: −60 dB empty, 0 dB full.
fn full(peak: f32) -> f32 {
    (1.0 + 20.0 * peak.max(1e-6).log10() / 60.0).clamp(0.0, 1.0)
}

/// A bar for each input, and in words the loudest.
#[component]
fn Levels(peaks: Vec<f32>) -> Element {
    if peaks.is_empty() {
        return rsx! { span { "data-input-level": "none", style: "color:{DIM};", "No input open" } };
    }
    let loudest = peaks.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1));
    let said = match loudest {
        Some((channel, peak)) if peak > 0.0 => format!("Input {} · {:.0} dB", channel + 1, 20.0 * peak.log10()),
        _ => "Silent".to_owned(),
    };
    rsx! {
        div { "data-input-level": "{said}", style: "display:flex;align-items:center;gap:10px;min-width:0;",
            div { style: "display:flex;flex-wrap:wrap;gap:2px;max-width:320px;",
                for (channel, peak) in peaks.into_iter().enumerate() {
                    {
                        let height = full(peak) * 20.0;
                        let ink = if peak >= 1.0 { BAD } else if peak >= 0.5 { WARN } else { GOOD };
                        rsx! {
                            div { key: "{channel}", style: "width:8px;height:20px;display:flex;align-items:flex-end;background:{GROUND};border-radius:2px;overflow:hidden;",
                                div { style: "width:8px;height:{height}px;background:{ink};" }
                            }
                        }
                    }
                }
            }
            span { style: "color:{DIM};font-size:12px;white-space:nowrap;", "{said}" }
        }
    }
}

/// What MIDI can send where playing starts in the middle.
const CHASED: [(midi_item::Chased, &str, &str); 6] = [
    (midi_item::Chased::Notes, "Held notes", "chase-notes"),
    (midi_item::Chased::Controllers, "Controllers", "chase-controllers"),
    (midi_item::Chased::Pedal, "Sustain pedal", "chase-pedal"),
    (midi_item::Chased::Bend, "Pitch bend", "chase-bend"),
    (midi_item::Chased::Pressure, "Pressure", "chase-pressure"),
    (midi_item::Chased::Program, "Program", "chase-program"),
];

/// The waits a seek's pre-roll offers, ms: Signal's rebuild lead (150) among them.
const SEEK_PREROLLS: [u32; 5] = [100, 150, 200, 300, 500];

/// Whether the card runs, in a dot's colour and words.
fn running(reading: &Reading) -> (&'static str, String) {
    if reading.lost {
        return (BAD, "Device gone · waiting for it".to_owned());
    }
    match (reading.rate.is_some(), reading.dropouts) {
        (false, _) => (BAD, "Not running".to_owned()),
        (true, 0) => (GOOD, "Running".to_owned()),
        (true, n) => (WARN, format!("Running · {}", crate::status::dropouts_word(n))),
    }
}

/// A rate in kHz as it's said: 44.1, 48.
fn khz(hz: u32) -> String {
    let khz = format!("{:.1}", f64::from(hz) / 1000.0);
    khz.strip_suffix(".0").map_or(khz.clone(), str::to_owned)
}

/// A buffer as its segment says it.
fn frames_word(frames: u32) -> String {
    frames.to_string()
}

/// A rate as its segment says it: 44.1 kHz, 48 kHz.
fn khz_word(hz: u32) -> String {
    format!("{} kHz", khz(hz))
}

/// A depth as its segment says it.
fn depth_word(ms: u32) -> String {
    format!("{ms} ms")
}

/// A latency, or a dash before the device runs.
fn ms_word(ms: Option<f64>) -> String {
    ms.map_or("–".to_owned(), |ms| format!("{ms:.1} ms"))
}

/// One reading in a row of them: its value, its label under it.
#[component]
fn Figure(label: &'static str, value: String) -> Element {
    rsx! {
        div { style: "display:flex; flex-direction:column; gap:1px;",
            span { style: "font-size:14px; font-weight:600;", "{value}" }
            span { style: "font-size:11px; color:{DIM};", "{label}" }
        }
    }
}

#[derive(Clone, Copy)]
struct Stacked(Signal<bool>);

/// A line under a field saying what it does.
#[component]
fn Note(children: Element) -> Element {
    let indent = if use_context::<Stacked>().0() { 14 } else { 202 };
    rsx! { div { style: "padding:0 14px 8px {indent}px; color:{DIM}; font-size:12px; line-height:16px;", {children} } }
}

// Native windows do not synthesize a button click for Enter and Space.
fn activates(event: &KeyboardEvent) -> bool {
    if !matches!(event.key().to_string().as_str(), "Enter" | " " | "Space") {
        return false;
    }
    event.prevent_default();
    event.stop_propagation();
    !event.is_auto_repeating()
}

#[component]
fn Press(
    style: String,
    onclick: EventHandler<()>,
    #[props(default)] reset_on_double: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut focused = use_signal(|| false);
    let mut pointed = use_signal(|| false);
    let ring = if focused() && !pointed() { "2px solid #8ec3ff" } else { "none" };
    rsx! {
        button {
            tabindex:"0", style:"{style};outline:{ring};outline-offset:1px;",
            // A press with the pointer shows no ring: only the keyboard's place does.
            onmousedown:move |_|pointed.set(true),
            onfocus:move |_|focused.set(true),onblur:move |_|{focused.set(false);pointed.set(false);},
            onkeydown:move |e|{pointed.set(false);if activates(&e){onclick.call(());}},
            onclick:move |_|onclick.call(()),
            ondoubleclick:move |_|if let Some(reset)=reset_on_double { reset.call(()); },
            ..attributes,
            {children}
        }
    }
}

/// A switch: on is lit.
#[component]
fn Toggle(on: bool, mark: &'static str, ontoggle: EventHandler<bool>) -> Element {
    let (track, align) = if on { (ACCENT, "flex-end") } else { (RAISED, "flex-start") };
    rsx! {
        Press {
            role:"switch",aria_label:mark,aria_checked:"{on}",
            "data-settings-toggle": "{mark}",
            "data-settings-on": "{on}",
            style: "display:flex;align-items:center;justify-content:{align};box-sizing:border-box;padding:2px;flex:none;width:38px;height:22px; border-radius:11px; background:{track}; border:1px solid {RULE}; cursor:pointer;",
            onclick: move |_| ontoggle.call(!on),
            reset_on_double:move |_|ontoggle.call(matches!(mark,"following"|"seek-preroll") || default_pick(mark)==1),
            div { style: "flex:none;width:16px; height:16px; border-radius:8px; background:#ffffff;" }
        }
    }
}

/// A field: its label right-aligned in a column, its control beside it.
#[component]
fn Field(#[props(into)] label: String, #[props(default)] dim: bool, children: Element) -> Element {
    let query = use_context::<Search>().0();
    let label_style = if use_context::<Stacked>().0() {
        "width:100%;text-align:left"
    } else {
        "width:174px;text-align:right"
    };
    let hit = field_matches(&label, &query);
    let highlight = if hit { "#1d3759" } else { "transparent" };
    let opacity = if dim { "0.45" } else { "1" };
    rsx! {
        div { key:"{hit}",style: "background:{highlight};min-height:36px;display:flex;flex-wrap:wrap;align-items:center;gap:8px 14px;padding:5px 14px;",
            onmounted:move|event|async move{
                if hit {drop(event.data().scroll_to(ScrollBehavior::Smooth).await);}
            },
            span { style: "flex:none; {label_style};line-height:17px; color:{DIM};", "{label}" }
            div { style: "flex:1 1 210px; min-width:0; display:flex;flex-wrap:wrap;align-items:center;opacity:{opacity};", {children} }
        }
    }
}

#[component]
/// A dropdown's face: the value chosen and a chevron; pressed, it says
/// where its foot is in Settings and how wide it is (`(left, foot,
/// width)`), for its list to drop there.
fn Select(value: String, open: bool, mark: &'static str, ontoggle: EventHandler<(f64, f64, f64)>) -> Element {
    let hardware = use_context::<Callback<AudioChange>>();
    let root = use_context::<Popups>().root;
    let mut face = use_signal(|| None::<Rc<MountedData>>);
    // Measured at the press: as it's mounted nothing is laid out yet (every
    // side is 0), and later the page is scrolled and the window resized.
    let toggle = move || {
        spawn(async move {
            let (Some(root), Some(face)) = (root.peek().clone(), face.peek().clone()) else {
                return;
            };
            if let (Ok(root), Ok(face)) = (root.get_client_rect().await, face.get_client_rect().await) {
                ontoggle.call((face.min_x() - root.min_x(), face.max_y() - root.min_y(), face.width()));
            }
        });
    };
    let mut focused = use_signal(|| false);
    // The list takes the keys as it opens; shut, they're its field's again,
    // or they'd go nowhere (Escape wouldn't shut the window either).
    let mut listed = use_hook(|| CopyValue::new(false));
    use_effect(use_reactive!(|(open,)| {
        if listed.replace(open) && !open {
            spawn(async move {
                let face = face.peek().clone();
                if let Some(face) = face {
                    let _ = face.set_focus(true).await;
                }
            });
        }
    }));
    let chevron = if open { "M4 10l4-4 4 4" } else { "M4 6l4 4 4-4" };
    let border = if open || focused() { ACCENT } else { RULE };
    rsx! {
        button {
            aria_label:mark, tabindex:"0",
            onfocus:move |_|focused.set(true),onblur:move |_|focused.set(false),
            onkeydown:move |e| if activates(&e) {toggle();},
            "data-settings-device": "{mark}",
            ondoubleclick:move |_|{

                hardware.call(if mark=="input"{AudioChange::Input(SYSTEM_DEFAULT.into())}else{AudioChange::Output(SYSTEM_DEFAULT.into())});
            },
            style: "color:{TEXT};font-size:13px;text-align:left;flex:1 1 0; min-width:0; max-width:380px; height:28px; display:flex; align-items:center; gap:8px; padding:0 10px; \
                    border-radius:7px; border:1px solid {border}; background:{GROUND}; cursor:pointer;",
            onmounted: move |event| face.set(Some(event.data())),
            onclick: move |_| toggle(),
            span { style: "flex:1 1 0; min-width:0; white-space:nowrap; overflow:hidden;", "{value}" }
            svg { key: "{open}", width: "14", height: "14", view_box: "0 0 16 16", style: "flex:none; width:14px; height:14px;",
                path { d: chevron, fill: "none", stroke: DIM, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
            }
        }
    }
}

/// A titled group of rows, as one card.
#[component]
fn Group(title: &'static str, children: Element) -> Element {
    rsx! {
        div { style: "display:flex; flex-direction:column; gap:6px;",
            div { style: "padding:0 4px; font-size:11px; font-weight:600; letter-spacing:0.04em; text-transform:uppercase; color:{FAINT};", "{title}" }
            div { "data-settings-group":title,style: "border:1px solid {RULE}; border-radius:10px; background:{CARD}; overflow-x:auto; display:flex; flex-direction:column; padding:4px 0;",
                {children}
            }
        }
    }
}

/// A segmented control: one value of `values`, the chosen one lit.
#[component]
fn Segments(values: Vec<u32>, on: Option<u32>, mark: &'static str, words: Callback<u32, String>, onpick: EventHandler<u32>) -> Element {
    rsx! {
        div { "data-settings-segments": "{mark}", style: "display:flex;flex-wrap:wrap; padding:2px; gap:2px; border-radius:8px; background:{GROUND}; border:1px solid {RULE};",
            for value in values {
                {
                    let lit = on == Some(value);
                    let (bg, ink, weight) = if lit { (ACCENT, "#ffffff", 600) } else { ("transparent", DIM, 500) };
                    rsx! {
                        Press {
                            key: "{value}",
                            aria_pressed:"{lit}",
                            title:if value==default_pick(mark) {"Default"}else{""},
                            "data-settings-pick": "{mark}-{value}",
                            "data-settings-on": "{lit}",
                            style: "border:0;font-size:12px;min-width:36px; height:24px; display:flex; align-items:center; justify-content:center; padding:0 5px; \
                                    border-radius:6px; background:{bg}; color:{ink}; font-weight:{weight}; cursor:pointer;",
                            onclick: move |_| onpick.call(value),
                            reset_on_double:move |_|onpick.call(default_pick(mark)),
                            {words.call(value)}
                        }
                    }
                }
            }
        }
    }
}

/// The sample rate: type any rate (Enter or leaving the field takes it),
/// or pick one of the usual ones from the list, as REAPER's field.
#[component]
fn RateField(rate: Option<u32>, onpick: EventHandler<u32>) -> Element {
    let mut typed = use_signal(|| None::<String>);
    let mut open = use_signal(|| false);
    let shown = typed().unwrap_or_else(|| rate.map_or_else(String::new, |hz| hz.to_string()));
    let mut take = move || {
        if let Some(hz) = typed
            .peek()
            .as_deref()
            .and_then(|text| text.trim().parse::<u32>().ok())
            .filter(|hz| (8_000..=384_000).contains(hz))
        {
            onpick.call(hz);
        }
        typed.set(None);
    };
    rsx! {
        div { style: "display:flex; flex-direction:column; gap:4px;",
            div { style: "display:flex; align-items:center; gap:0; height:28px; border-radius:7px; border:1px solid {RULE}; background:{GROUND};",
                input {
                    "data-settings-rate": "",ondoubleclick:move |_|{typed.set(None);onpick.call(0);},
                    r#type: "text",
                    value: "{shown}",
                    style: "width:90px; height:26px; padding:0 8px; border:none; background:transparent; color:{TEXT}; font-size:13px; font-family:{FONT};",
                    oninput: move |event| typed.set(Some(event.value())),
                    onkeyup: move |event| event.stop_propagation(),
                    onkeydown: move |event| {
                        event.stop_propagation();
                        if event.key().to_string() == "Enter" {
                            take();
                        }
                    },
                    onblur: move |_| take(),
                }
                span { style: "padding:0 6px 0 0; color:{DIM};", "Hz" }
                Press {
                    aria_label:"Sample rates",
                    "data-settings-rate-list": "",
                    style: "background:transparent;border:0;width:26px; height:26px; display:flex; align-items:center; justify-content:center; border-left:1px solid {RULE}; cursor:pointer;",
                    onclick: move |_| open.toggle(),
                    svg { width: "14", height: "14", view_box: "0 0 16 16", style: "width:14px; height:14px;",
                        path { d: "M4 6l4 4 4-4", fill: "none", stroke: DIM, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                    }
                }
            }
            if open() {
                div { style: "display:flex; flex-direction:column; padding:4px; border-radius:7px; border:1px solid {RULE}; background:{GROUND};",
                    for hz in RATES {
                        {
                            let on = rate == Some(hz);
                            let (bg, ink) = if on { (RAISED, TEXT) } else { ("transparent", DIM) };
                            rsx! {
                                Press { key: "{hz}", "data-settings-pick": "rate-{hz}", style: "border:0;min-height:26px; display:flex; align-items:center; padding:0 8px; border-radius:5px; background:{bg}; color:{ink}; cursor:pointer;",
                                    onclick: move |_| {
                                        open.set(false);
                                        onpick.call(hz);
                                    },
                                    "{khz_word(hz)}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// MIDI: every input and output, as REAPER's MIDI Devices page lists them:
/// each on or off, and what it follows or sends.
#[component]
fn MidiPage(reading: Reading, on_change: EventHandler<AudioChange>) -> Element {
    use midi_device::{Direction, MidiDeviceAction as A};
    let state = reading.ports.clone();
    let present = |direction: Direction| {
        state
            .ports
            .iter()
            .filter(move |port| port.direction == direction)
            .cloned()
            .collect::<Vec<_>>()
    };
    let (inputs, outputs) = (present(Direction::Input), present(Direction::Output));
    rsx! {

        Group { title: "Inputs",
            PortHead { columns: &["Device", "On", "Channels", "Clock", "Transport"] }
            if inputs.is_empty() {
                div { style: "padding:8px 14px; color:{FAINT};", "No MIDI inputs plugged in" }
            }
            for port in inputs {
                {
                    let settings = state.input(&port.id);
                    let (a, b, c) = (port.id.clone(), port.id.clone(), port.id.clone());
                    let channels = if settings.channels == midi_device::Channels::ALL { "All".to_owned() } else { format!("{} of 16", (1..=16).filter(|ch| settings.channels.has(*ch)).count()) };
                    rsx! {
                        PortRow { key: "{port.id.0}", name: port.name.clone(), on: settings.enabled, mark: "input",
                            ontoggle: move |on| on_change.call(AudioChange::Midi(A::EnableInput { port: a.clone(), enabled: on })),
                            PortCell { "{channels}" }
                            PortCell { Toggle { on: settings.clock, mark: "input-clock", ontoggle: move |on| on_change.call(AudioChange::Midi(A::SetInputSync { port: b.clone(), clock: on, transport: settings.transport })) } }
                            PortCell { Toggle { on: settings.transport, mark: "input-transport", ontoggle: move |on| on_change.call(AudioChange::Midi(A::SetInputSync { port: c.clone(), clock: settings.clock, transport: on })) } }
                        }
                    }
                }
            }
        }
        Group { title: "Outputs",
            PortHead { columns: &["Device", "On", "Patches", "Clock", "Transport"] }
            if outputs.is_empty() {
                div { style: "padding:8px 14px; color:{FAINT};", "No MIDI outputs plugged in" }
            }
            for port in outputs {
                {
                    let settings = state.output(&port.id);
                    let (a, b, c, d) = (port.id.clone(), port.id.clone(), port.id.clone(), port.id.clone());
                    rsx! {
                        PortRow { key: "{port.id.0}", name: port.name.clone(), on: settings.enabled, mark: "output",
                            ontoggle: move |on| on_change.call(AudioChange::Midi(A::EnableOutput { port: a.clone(), enabled: on })),
                            PortCell { PatchLead { ms: settings.patch_lead_ms, onpick: move |ms| on_change.call(AudioChange::Midi(A::SetPatchLead { port: d.clone(), ms })) } }
                            PortCell { Toggle { on: settings.clock, mark: "output-clock", ontoggle: move |on| on_change.call(AudioChange::Midi(A::SetOutputSync { port: b.clone(), clock: on, transport: settings.transport })) } }
                            PortCell { Toggle { on: settings.transport, mark: "output-transport", ontoggle: move |on| on_change.call(AudioChange::Midi(A::SetOutputSync { port: c.clone(), clock: settings.clock, transport: on })) } }
                        }
                    }
                }
            }
        }
        Note { "Patches: how long before the next song of a set a synth is told its patch, so it has loaded it by then. Click for more, right-click for less, double-click to reset." }
        Note { "Ports that aren't plugged in keep their settings, and take them up when they come back." }
    }
}

/// The leads a press goes through, ms.
const PATCH_LEADS: [u16; 6] = [0, 100, 200, 300, 450, midi_device::MOST_PATCH_LEAD_MS];

/// The lead after `ms`, or before it: round at the ends.
fn next_lead(ms: u16, back: bool) -> u16 {
    let [first, .., last] = PATCH_LEADS;
    if back {
        PATCH_LEADS.into_iter().rev().find(|lead| *lead < ms).unwrap_or(last)
    } else {
        PATCH_LEADS.into_iter().find(|lead| *lead > ms).unwrap_or(first)
    }
}

/// How far ahead an output's patches go: a press picks the next, a right
/// press the one before, a double click puts it back.
#[component]
fn PatchLead(ms: u16, onpick: EventHandler<u16>) -> Element {
    rsx! {
        div { "data-midi-lead": "{ms}", style: "cursor:pointer; padding:2px 6px; border:1px solid {RULE}; border-radius:4px; color:{TEXT}; white-space:nowrap;",
            onclick: move |_| onpick.call(next_lead(ms, false)),
            oncontextmenu: move |event| {
                event.prevent_default();
                onpick.call(next_lead(ms, true));
            },
            ondoubleclick: move |_| onpick.call(midi_device::OutputSettings::default().patch_lead_ms),
            "{ms} ms"
        }
    }
}

/// The columns of a port table: the device's name widest.
const PORT_COLUMNS: &str = "minmax(0, 1fr) 56px 80px 64px 72px";

/// A port table's heading row.
#[component]
fn PortHead(columns: &'static [&'static str]) -> Element {
    rsx! {
        div { style: "display:grid; min-width:376px;grid-template-columns:{PORT_COLUMNS}; gap:8px; padding:4px 14px 6px; border-bottom:1px solid {RULE}; font-size:11px; color:{FAINT};",
            for column in columns.iter() {
                span { key: "{column}", "{column}" }
            }
        }
    }
}

/// A port's row: its name, on or off, then its other cells.
#[component]
fn PortRow(name: String, on: bool, mark: &'static str, ontoggle: EventHandler<bool>, children: Element) -> Element {
    let ink = if on { TEXT } else { DIM };
    rsx! {
        div { "data-midi-port": "{mark}", "data-midi-name": "{name}", style: "display:grid; min-width:376px;grid-template-columns:{PORT_COLUMNS}; gap:8px; align-items:center; min-height:34px; padding:0 14px;",
            span { style: "min-width:0; white-space:nowrap; overflow:hidden; color:{ink};", "{name}" }
            Toggle { on, mark, ontoggle }
            {children}
        }
    }
}

/// A cell of a port's row.
#[component]
fn PortCell(children: Element) -> Element {
    rsx! { div { style: "min-width:0; display:flex; align-items:center; color:{DIM};", {children} } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_controls_by_their_words_and_aliases() {
        for (query, page, label) in [
            ("low space", Section::Recording, "Warn when less than"),
            ("loudness", Section::Export, "Level"),
            ("crossfade", Section::Editing, "Crossfade"),
            ("autosave", Section::General, "Autosave"),
            ("REAPER", Section::Keyboard, "Keys and mouse"),
            ("meter", Section::Appearance, "Meter update rate"),
            ("stop the export", Section::Export, "If a plug-in stops during an export"),
            ("Sample rate", Section::Audio, "Sample rate"),
            ("rescan", Section::Plugins, "Catalog"),
            ("look for effects", Section::Appearance, "All effects"),
        ] {
            assert!(matches_for(query).contains(&page));
            assert!(field_matches(label, query));
        }
        assert_eq!(search_page("Export", &matches_for("export"), Section::General), Section::Export);
        assert!(matches_for("unknown preference").is_empty());
        assert!(!field_matches("Input", ""));
    }

    #[test]
    fn a_patch_lead_goes_round_both_ways_from_any() {
        let most = midi_device::MOST_PATCH_LEAD_MS;
        for (ms, next, before) in [(0, 100, most), (200, 300, 100), (250, 300, 200), (most, 0, 450)] {
            assert_eq!((next_lead(ms, false), next_lead(ms, true)), (next, before), "{ms}");
        }
    }

    #[test]
    fn its_cross_escape_and_ctrl_w_close_the_window() {
        let w = Key::Character("w".into());
        assert!(closes(&Key::Named(NamedKey::Escape), Modifiers::empty()));
        assert!(closes(&w, Modifiers::CONTROL) && closes(&w, Modifiers::META));
        assert!(!closes(&w, Modifiers::empty()), "typed in a field");
        #[component]
        fn Strip() -> Element {
            let shut = use_context::<Rc<Cell<u32>>>();
            rsx! {
                window_parts::Parts {}
                div { style: "width:700px; height:120px; background:{GROUND}; font-family:{FONT};",
                    TitleStrip { onclose: move |()| shut.set(shut.get() + 1) }
                }
            }
        }
        let shut = Rc::new(Cell::new(0_u32));
        let dom = VirtualDom::new(Strip).with_root_context(shut.clone());
        let mut window = headless_window::Headless::new(dom, (700, 120), 0.0);
        window.settle(20.0);
        if let Some(file) = std::env::var_os("SETTINGS_STRIP_PNG") {
            headless_window::write_png(std::path::Path::new(&file), &window.pixels()).unwrap();
        }
        if CROSS {
            let at = window.middle("[data-settings-close]").expect("its cross");
            window.down(at, 40.0);
            window.up(at, 60.0);
            window.settle(80.0);
            assert_eq!(shut.get(), 1);
        }
    }

    #[test]
    fn a_rate_is_said_as_its_segment_says_it() {
        assert_eq!(khz(48_000), "48");
        assert_eq!(khz(44_100), "44.1");
        assert_eq!(khz(88_200), "88.2");
    }

    #[test]
    fn the_status_line_says_running_and_its_dropouts() {
        assert_eq!(running(&Reading::default()).1, "Not running");
        let clean = Reading {
            rate: Some(48_000),
            ..Reading::default()
        };
        assert_eq!(running(&clean).1, "Running");
        let gone = Reading {
            lost: true,
            ..clean.clone()
        };
        assert_eq!(running(&gone), (BAD, "Device gone · waiting for it".to_owned()));
        assert_eq!(running(&Reading { dropouts: 3, ..clean }).1, "Running · 3 dropouts");
        assert_eq!(ms_word(None), "–");
        assert_eq!(ms_word(Some(5.33)), "5.3 ms");
    }

    #[test]
    fn the_seek_preroll_offers_signals_lead_and_its_switches_are_the_projects_actions() {
        assert!(SEEK_PREROLLS.contains(&project::SeekPreroll::default().ms));
        assert!(SEEK_PREROLLS.iter().all(|ms| *ms <= project::MAX_SEEK_PREROLL_MS));
        use project::SeekPrerollAction as A;
        assert_eq!(
            AudioChange::SeekPrerollPlayback(false).action(),
            actions::Action::SeekPreroll(A::SetForPlayback { on: false })
        );
        assert_eq!(
            AudioChange::SeekPrerollLiveInput(true).action(),
            actions::Action::SeekPreroll(A::SetForLiveInput { on: true })
        );
        assert_eq!(
            AudioChange::SeekPrerollLength(200).action(),
            actions::Action::SeekPreroll(A::SetLength { ms: 200 })
        );
    }
}

#[derive(Clone, Copy)]
struct Search(Signal<String>);

fn field_matches(label: &str, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    let extra = match label {
        "If a plug-in stops during an export" => "plugin crash warn me stop the export finish and report",
        "Keys and mouse" => "reaper import action list shortcuts bindings",
        "Open Session on" => "startup home last song",
        "Start here" => "first run welcome example song old settings",
        "Test sound" => "tone speaker check",
        "Input level" => "meter microphone permission",
        "Settings file" => "import export",
        "Format" => "aiff wav",
        "Depth" | "WAV depth" => "format 24-bit pcm 32-bit float",
        "Level" => "loudness target",
        "File name" => "pattern",
        "Warn when less than" => "low space",
        "Pass" => "new pass",
        "All effects" => "look for effects skin interface factory eclipse",
        "While playing back" | "With live input" | "Wait (ms)" => "seek pre-roll",
        "Catalog" => "rescan failed blocked plug-ins clap vst3",
        "Time zooms about" => "edit cursor pointer middle of view",
        "At the end of the song" => "transport stop keep playing",
        "When playback stops" => "transport return to start stay in place",
        "Join with an invitation" | "Invite someone" => "team organisation member account",
        "Rows zoom about" => "track under pointer middle of view center top",
        _ => "",
    };
    !query.is_empty() && (label.to_lowercase().contains(&query) || extra.contains(&query))
}

fn search_page(query: &str, found: &[Section], chosen: Section) -> Section {
    found
        .iter()
        .copied()
        .find(|p| p.name().eq_ignore_ascii_case(query.trim()))
        .or_else(|| found.contains(&chosen).then_some(chosen))
        .or_else(|| found.first().copied())
        .unwrap_or(chosen)
}

fn matches_for(query: &str) -> Vec<Section> {
    let query = query.trim().to_lowercase();
    Section::ALL.into_iter().filter(|section|{
        let terms=match section {
            Section::Audio=>"output input format sample rate buffer size latency buffer guard render ahead guard block seek pre-roll while playing back with live input wait glitches dropouts",
            Section::Recording=>"wav depth format 24-bit pcm 32-bit float takes take name recording folder warn when less than low space keep what you play before capture just played timing count-in pre-roll post-roll input names monitor new tracks",
            Section::Midi=>"inputs outputs port device channels clock transport sync",
            Section::Plugins=>"plugins standard folders additional folder add folder catalog rescan plug-ins failed blocked clap vst3",
            Section::Appearance=>"meter update rate line at pointer look for effects all effects skin interface factory",
            Section::Editing=>"split fade crossfade fade shape auto-crossfade snap ripple double-click an item time zooms about rows zoom about drag zooms horizontally drag zooms vertically cursor middle of view top track under pointer",
            Section::Privacy=>"telemetry usage crash reports",
            Section::Keyboard=>"key set reaper keyboard mouse shortcuts bindings action list import",
            Section::General=>"autosave copies per song recovery backup folder undo steps startup device settings return to start stay in place open session on last song home transport at the end of the song stop keep playing when playback stops settings file import export",
            Section::Devices=>"account sign in organisation organisations team members invite invitation join show link let other devices on this network follow connected new pass",
            Section::Export=>"aiff wav depth format sample rate channels mono stereo dither triangular loudness level render folder file name pattern plugin if a plug-in stops during an export warn me crash stop the export finish and report",
        };
        (section!=&Section::Devices || crate::show_follow::status().is_some()) && (terms.contains(&query)||section.name().to_lowercase().contains(&query))
    }).collect()
}

/// What a double-click puts `mark`'s setting back to.
pub(crate) fn default_pick(mark: &str) -> u32 {
    match mark {
        "rate" => 48000,
        "sample" | "snap" | "auto_crossfade" | "warn_minutes" => 1,
        "copies" | "crossfade_ms" => 10,
        "undo" => 100,
        "depth" => 32,
        "pre-bars" | "post-bars" => 2,
        "meter-hz" => mixer_view_model::meters::DEFAULT_HZ,
        "guard-depth" => render_ahead::RenderAhead::default().depth_ms,
        "guard-block" => render_ahead::RenderAhead::default().block_frames,
        "seek-preroll-ms" => project::SeekPreroll::default().ms,
        _ => 0,
    }
}

fn reset(page: Section, apply: Callback<serde_json::Value>, audio: EventHandler<AudioChange>, now: &Reading) {
    use midi_device::{Direction, MidiDeviceAction as A};
    match page {
        Section::Recording => {
            apply.call(json!({"recording":device_settings::RecordingDefaults::default()}));
            for change in [
                AudioChange::Count(false),
                AudioChange::Roll(true, false),
                AudioChange::Roll(false, false),
                AudioChange::Bars(true, 0),
                AudioChange::Bars(false, 0),
            ] {
                audio.call(change);
            }
        }
        Section::General => {
            apply.call(json!({"recovery":device_settings::RecoveryDefaults::default()}));
            apply.call(json!({"stop":"return"}));
            apply.call(json!({"open_home":false}));
        }
        Section::Devices => apply.call(json!({"following":true})),
        Section::Editing => {
            apply.call(json!({"editing":device_settings::EditingDefaults::default()}));
            apply.call(json!({"display":{"time_anchor":0,"row_anchor":0,"drag_time":false,"drag_rows":false}}));
        }
        Section::Appearance => {
            apply.call(json!({"display":{"pointer_line":false,"meter_hz":60}}));
            apply.call(json!({"effect_looks":null}));
        }
        Section::Plugins => apply.call(json!({"plugin_folders":[]})),
        Section::Export => {
            apply.call(json!({"export_defaults":device_settings::ExportDefaults::default()}));
            apply.call(json!({"plugin_failure":"warn"}));
        }
        Section::Audio => {
            let guard = render_ahead::RenderAhead::default();
            let seek = project::SeekPreroll::default();
            for (what, ..) in CHASED {
                audio.call(AudioChange::Chase(what, true));
            }
            for change in [
                AudioChange::Guard(guard.on),
                AudioChange::GuardDepth(guard.depth_ms),
                AudioChange::GuardBlock(guard.block_frames),
                AudioChange::SeekPrerollPlayback(seek.playback),
                AudioChange::SeekPrerollLiveInput(seek.live_input),
                AudioChange::SeekPrerollLength(seek.ms),
                AudioChange::Output(SYSTEM_DEFAULT.into()),
                AudioChange::Input(SYSTEM_DEFAULT.into()),
                AudioChange::Rate(0),
                AudioChange::Block(0),
            ] {
                audio.call(change);
            }
        }
        Section::Midi => {
            for p in &now.ports.ports {
                let port = p.id.clone();
                if p.direction == Direction::Output {
                    audio.call(AudioChange::Midi(A::SetPatchLead {
                        port: port.clone(),
                        ms: midi_device::OutputSettings::default().patch_lead_ms,
                    }));
                }
                for action in match p.direction {
                    Direction::Input => [
                        A::EnableInput {
                            port: port.clone(),
                            enabled: false,
                        },
                        A::SetInputSync {
                            port,
                            clock: false,
                            transport: false,
                        },
                    ],
                    Direction::Output => [
                        A::EnableOutput {
                            port: port.clone(),
                            enabled: false,
                        },
                        A::SetOutputSync {
                            port,
                            clock: false,
                            transport: false,
                        },
                    ],
                } {
                    audio.call(AudioChange::Midi(action));
                }
            }
        }
        Section::Privacy | Section::Keyboard => {}
    }
}
