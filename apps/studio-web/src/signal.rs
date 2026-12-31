//! Signal's pages (`signal-live-view`) over a profile, unplugged (a
//! controller) until Load, which starts the rig one of two ways
//! (`docs/web.md`, "Signal"):
//!
//! - **Practice**: in this page's AudioWorklet (`apps/signal/web-assembly`):
//!   `SignalRig` from its `signal_rig.js`, the instrument from the input
//!   and channel picked, each capture the profile names read from the site
//!   (the factory's) or from Drive (`Studio/Signal/<path>`), and a
//!   [`LinkedRig`] the pages play, its calls carried to the worklet's port
//!   about 30 times a second. The sidebar shows the latency, measured with
//!   a loopback, and says plainly when it is too late to play live.
//! - **Live**: the rig runs natively, in Signal as a Remote device; this
//!   page reaches it through that machine's gateway (`wss://`, the rig
//!   link's pass) and is its controls (`signal_rig_link::RigDial`).
//!
//! The profile is the factory's Worship rig, served beside the page
//! (`signal/factory/`). Signal's site opens straight into it
//! ([`RigFirst`]); Studio's Signal tab shows it over the set's library.
//!
//! In a mode that hears (the engine plays the set), a practice rig is made
//! in the engine's context and mounted into its graph (`engine.mountSignal`):
//! heard through a track of its own (input channel [`SIGNAL_INPUT`],
//! armed, monitored). In Control it plays on its own.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use launcher_model::navigation::Tab;
use signal_live_view::{
    AskFile, AudioDevice, AudioHere, AudioPanel, FileAsked, LinkState, Live, LiveLink, LiveRef, Practice, RigHere, RigMode, RigState,
};
use signal_performance::Profile;
use studio_web_assembly::LinkedRig;

use crate::library::Library;
use crate::song_rig_page::{SongRig, SongRigPage};

/// Where Signal's browser rig is served: `apps/signal/web-assembly`'s module and
/// scripts, copied beside the page (`just signal-into`), the factory library in its `factory/`.
pub fn signal_base() -> String {
    format!("{}/signal/", crate::browser::app())
}

/// The engine's input channel the rig plays into.
pub const SIGNAL_INPUT: u32 = 2;

/// The track the rig is heard through in the engine: its own, added to each
/// session the engine loads (never saved: it's this page's).
const SIGNAL_TRACK: u64 = 0x5167_0000;

/// What makes the engine hear the rig: its track on [`SIGNAL_INPUT`], armed, monitored.
pub fn signal_track() -> Vec<project::ProjectAction> {
    use mixer::{Input, MixerAction, Monitoring};
    use track::{Track, TrackAction, TrackId};
    let id = TrackId(SIGNAL_TRACK);
    vec![
        TrackAction::AddTrack {
            track: Track::new(id, "Signal"),
        }
        .into(),
        MixerAction::SetInput {
            id,
            input: Some(Input::Audio { channel: SIGNAL_INPUT }),
            port: None,
        }
        .into(),
        MixerAction::SetRecordArm { id, armed: true }.into(),
        MixerAction::SetMonitoring {
            id,
            monitoring: Monitoring::On,
        }
        .into(),
    ]
}

/// Drive's folder for the files a profile names (captures, cabinet IRs).
const SIGNAL_FILES: &str = "Studio/Signal";

/// The factory library beside the rig (`apps/signal/factory`, as Signal ships it).
const FACTORY_PROFILE: &str = "factory/profiles/Worship.json";
/// Where the factory's captures are served, under [`signal_base`]: what its `{captures}` becomes.
const FACTORY_CAPTURES: &str = "factory/captures";

/// The factory Worship profile (`text`, as Signal ships it), its captures
/// named where the site serves them.
///
/// # Errors
///
/// It isn't a profile.
pub fn factory_profile(text: &str) -> Result<Profile, String> {
    serde_json::from_str(&text.replace("{captures}", FACTORY_CAPTURES)).map_err(|why| format!("the factory profile: {why}"))
}

/// Where a file a block names is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Beside the page, under [`signal_base`] (the factory's): this path.
    Site(String),
    /// Drive, at this path.
    Drive(String),
}

/// Where `path` (as a profile names it) is read from.
pub fn source_of(path: &str) -> Source {
    let path = path.trim_start_matches('/');
    if path.starts_with("factory/") {
        Source::Site(path.to_owned())
    } else {
        Source::Drive(format!("{SIGNAL_FILES}/{path}"))
    }
}

/// What this browser (its user agent) is known to add, when it's much:
/// the measured figures in `docs/web.md`.
pub fn browser_word(agent: &str) -> Option<&'static str> {
    let chromium = agent.contains("Chrome/") || agent.contains("Chromium/");
    let firefox = agent.contains("Firefox/");
    let safari = agent.contains("Safari/") && !chromium && !firefox;
    if safari {
        Some("Safari adds about 100 ms: fine to practise. To play live, use Live, or Firefox on a Mac.")
    } else if agent.contains("Windows") {
        Some("Browsers on Windows add 60 ms or more: fine to practise. To play live, use Live.")
    } else if agent.contains("Linux") && !agent.contains("Android") && chromium {
        Some("Chrome on Linux holds a large output buffer: Firefox is quicker here.")
    } else {
        None
    }
}

/// The rig started here: the mirror the pages play, and what it plays through.
#[derive(Clone)]
struct Started {
    linked: Arc<LinkedRig>,
    /// The screen made for it: another page and back finds it as it was left.
    screen: Rc<std::cell::OnceCell<Rc<Live>>>,
    /// Where it plays, as the top bar says it: this browser, or the machine.
    place: String,
    /// The profile it plays, when it isn't the page's (a machine's own, in live mode).
    profile: Option<Profile>,
    /// The files its blocks name that aren't on the site or in Drive.
    missing: Vec<String>,
    /// The worklet's node, for a practice rig.
    #[cfg(target_arch = "wasm32")]
    rig: Option<wasm_bindgen::JsValue>,
    /// Set when it's unloaded: the link stops carrying.
    stopped: Rc<Cell<bool>>,
    /// The engine it plays into, if it was mounted.
    engine: Option<crate::engine::EnginePlayer>,
}

impl PartialEq for Started {
    fn eq(&self, other: &Started) -> bool {
        Arc::ptr_eq(&self.linked, &other.linked)
    }
}

/// The link to a machine's rig (live mode), while it's open.
struct Remote {
    #[cfg(target_arch = "wasm32")]
    link: studio_web_assembly::RigLink,
    /// The machine, as the top bar names it (its address's host).
    #[cfg(target_arch = "wasm32")]
    place: String,
    closed: Cell<bool>,
}

/// A machine's name from its gateway's address: `wss://studio.example.ts.net:47713` → `studio`.
pub fn machine_of(address: &str) -> String {
    let host = address
        .split("://")
        .last()
        .unwrap_or(address)
        .split(['/', ':'])
        .next()
        .unwrap_or(address);
    let first = host.split('.').next().unwrap_or(host);
    if first.is_empty() || first.parse::<u8>().is_ok() {
        host.to_owned()
    } else {
        first.to_owned()
    }
}

/// Studio's Signal tab, over the set's library (its Drive) and the engine's door.
#[component]
pub fn SignalTab(
    tab: Tab,
    library: Option<Library>,
    door: Option<crate::players::Door>,
    #[props(default)] whole: bool,
    /// A song's own rig, opened from its mixer: that one, instead of the tab's.
    #[props(default)]
    of_song: Option<SongRig>,
) -> Element {
    if let Some(of) = of_song {
        return rsx! { SongRigPage { of } };
    }
    rsx! { FactoryRig { tab, library, door, whole } }
}

/// The factory's rig, once it's read.
#[component]
fn FactoryRig(tab: Tab, library: Option<Library>, door: Option<crate::players::Door>, whole: bool) -> Element {
    let profile = use_resource(|| async { load_factory_profile().await });
    let Some(profile) = profile.read().clone() else {
        return rsx! {
            div { "data-signal-opening": "", style: "position:absolute; inset:0; display:flex; align-items:center; justify-content:center; color:#9aa0aa; font:14px system-ui, sans-serif;", "Opening the rig…" }
        };
    };
    rsx! { RigScreen { tab, profile, library, door, whole } }
}

/// Signal's site at its root: the rig's whole screen, the factory Worship
/// profile, no sign-in (the set's library lives on fasttrackstudio.app).
#[component]
pub fn RigFirst() -> Element {
    rsx! { SignalTab { tab: Tab::Signal, library: None, door: None, whole: true } }
}

/// The factory profile, from beside the rig; the starter when it isn't served.
async fn load_factory_profile() -> Profile {
    let text = crate::browser::get_text(&format!("{}{FACTORY_PROFILE}", signal_base())).await;
    text.and_then(|text| factory_profile(&text).ok())
        .unwrap_or_else(|| signal_performance::worship_guitar(FACTORY_CAPTURES))
}

/// The way from the rig's own page to the setlists, over it: the app's.
#[derive(Clone, Copy, PartialEq)]
pub struct ToSets(pub EventHandler<()>);

/// The one rig of a page whose setlists open over it: a song's Signal tab
/// shows the rig playing beneath, and never starts a second.
#[derive(Clone, Copy)]
struct OneRig {
    started: Signal<Option<Started>>,
    loading: Signal<bool>,
    remote: Signal<Option<Rc<Remote>>>,
    live: Signal<LiveLink>,
}

impl OneRig {
    /// Signals of the whole page's (`shared`), or of the screen asking.
    fn new(shared: bool) -> OneRig {
        let link = LiveLink {
            address: stored::address(),
            has_pass: !stored::pass().is_empty(),
            state: LinkState::Off,
        };
        if shared {
            let page = ScopeId::APP;
            return OneRig {
                started: Signal::new_in_scope(None, page),
                loading: Signal::new_in_scope(false, page),
                remote: Signal::new_in_scope(None, page),
                live: Signal::new_in_scope(link, page),
            };
        }
        OneRig {
            started: Signal::new(None),
            loading: Signal::new(false),
            remote: Signal::new(None),
            live: Signal::new(link),
        }
    }
}

fn use_rig(whole: bool) -> OneRig {
    use_hook(|| {
        if let Some(rig) = try_consume_context::<OneRig>() {
            return rig;
        }
        let shared = whole && try_consume_context::<ToSets>().is_some();
        let rig = OneRig::new(shared);
        if shared { dioxus::core::provide_root_context(rig) } else { rig }
    })
}

#[component]
fn RigScreen(tab: Tab, profile: Profile, library: Option<Library>, door: Option<crate::players::Door>, whole: bool) -> Element {
    let OneRig {
        mut started,
        mut loading,
        mut remote,
        mut live,
    } = use_rig(whole);
    let mut failed = use_signal(|| None::<String>);
    let mut mode = use_signal(stored::mode);
    let mut practice = use_signal(|| Practice {
        browser: stored::agent().as_deref().and_then(browser_word).map(str::to_owned),
        ..Practice::default()
    });
    let state = match (&*started.read(), loading()) {
        (Some(_), _) => RigState::Loaded,
        // Starting (the browser asks for the microphone): presses wait.
        (None, true) => RigState::Controller { failed: None },
        (None, false) => RigState::Controller { failed: failed() },
    };
    let on_load = {
        let profile = profile.clone();
        EventHandler::new(move |load: bool| {
            if mode() == RigMode::Live {
                let Some(link) = remote() else {
                    failed.set(Some("connect to the Signal computer first (Live, below)".to_owned()));
                    return;
                };
                failed.set(None);
                ask_remote(&link, load);
                return;
            }
            if !load {
                if let Some(was) = started.take() {
                    unload(&was);
                }
                return;
            }
            if loading() || started.peek().is_some() {
                return;
            }
            loading.set(true);
            let (profile, library) = (profile.clone(), library.clone());
            // In Studio the rig is a track of the set's engine. In Signal it has its
            // own sound: a song that loads never holds it up.
            let in_the_engine = crate::product::get().plays_tracks();
            let engine = door.as_ref().filter(|_| in_the_engine).and_then(|door| door.0.engine());
            spawn(async move {
                match start(&profile, library.as_ref(), engine).await {
                    Ok(now) => {
                        failed.set(None);
                        refresh_practice(&now, practice).await;
                        started.set(Some(now));
                    }
                    Err(why) => failed.set(Some(why)),
                }
                loading.set(false);
            });
        })
    };
    let on_mode = EventHandler::new(move |picked: RigMode| {
        if picked == mode() {
            return;
        }
        // The other mode's rig stops: one rig at a time.
        if let Some(was) = started.take() {
            unload(&was);
        }
        if let Some(link) = remote.take() {
            link.closed.set(true);
        }
        live.write().state = LinkState::Off;
        stored::set_mode(picked);
        mode.set(picked);
    });
    let on_input = EventHandler::new(move |(device, channel): (String, u32)| {
        let Some(now) = started() else { return };
        spawn(async move {
            let refused = use_input(&now, &device, channel).await.err();
            refresh_practice(&now, practice).await;
            if refused.is_some() {
                practice.write().note = refused;
            }
        });
    });
    let on_output = EventHandler::new(move |device: String| {
        let Some(now) = started() else { return };
        spawn(async move {
            use_output(&now, &device).await;
            refresh_practice(&now, practice).await;
        });
    });
    let on_measure = EventHandler::new(move |()| {
        let Some(now) = started() else { return };
        practice.write().measuring = true;
        spawn(async move {
            let heard = measure(&now).await;
            refresh_practice(&now, practice).await;
            let mut shown = practice.write();
            shown.measuring = false;
            match heard {
                Ok(true) => {}
                Ok(false) => {
                    shown.note = Some(
                        "No click heard: patch an output back to this input (a cable, or the interface's loopback), then Measure."
                            .to_owned(),
                    )
                }
                Err(why) => shown.note = Some(why),
            }
        });
    });
    let on_connect = EventHandler::new(move |(address, typed): (String, String)| {
        let pass = if typed.trim().is_empty() {
            stored::pass()
        } else {
            typed.trim().to_owned()
        };
        let address = address.trim().to_owned();
        if address.is_empty() || pass.is_empty() {
            live.write().state = LinkState::Failed("its address and its pass, both".to_owned());
            return;
        }
        stored::set_live(&address, &pass);
        {
            let mut link = live.write();
            link.address = address.clone();
            link.has_pass = true;
            link.state = LinkState::Connecting;
        }
        spawn(async move {
            match connect(&address, &pass).await {
                Ok(link) => {
                    remote.set(Some(link.clone()));
                    carry_remote(link, started, live);
                }
                Err(why) => live.write().state = LinkState::Failed(why),
            }
        });
    });
    let on_disconnect = EventHandler::new(move |()| {
        if let Some(link) = remote.take() {
            link.closed.set(true);
        }
        started.set(None);
        live.write().state = LinkState::Off;
    });
    let panel = use_memo(move || {
        Some(AudioPanel {
            mode: mode(),
            practice: practice(),
            live: live(),
            on_mode,
            on_input,
            on_output,
            on_measure,
            on_connect,
            on_disconnect,
        })
    });
    use_context_provider(|| AudioHere(panel.into()));
    // A file of the player's own for a block whose file isn't on the site or
    // in Drive: kept in this browser, and the rig loaded again with it.
    let on_ask = use_callback(move |asked: FileAsked| {
        spawn(async move {
            match choose(&asked).await {
                Ok(true) => {
                    on_load.call(false);
                    on_load.call(true);
                }
                Ok(false) => {}
                Err(why) => (asked.chosen)(Err(why)),
            }
        });
    });
    use_context_provider(|| AskFile(on_ask));
    // Made again as the rig's state changes (the sidebar reads it once, the
    // page holds its `Live`): a one-item list keyed by the state, the way
    // Dioxus remounts for certain.
    let key = format!(
        "{state:?}{}{:?}",
        loading(),
        started.read().as_ref().map(|now| Arc::as_ptr(&now.linked))
    );
    let here = RigHere { state, on_load };
    let now = started();
    // A phone's width: the rig's pages, one at a time, the tabs at the foot.
    let width = crate::browser::use_width();
    let phone = whole && width() <= launcher_view::PHONE_WIDTH;
    let page = use_phone_page(tab);
    let out = try_use_context::<ToSets>().map(|ToSets(to)| WayOut {
        name: "Setlists",
        icon: launcher_view::I::Setlist,
        to,
    });
    rsx! {
        for key in [key] {
            SignalPage { key: "{key}", tab: if phone { page.0() } else { tab }, profile: profile.clone(), started: now.clone(), here: here.clone(), whole: whole && !phone }
        }
        if phone {
            PhoneTabs { on: page.0(), onpick: move |to| page.1.call(to), out }
        }
    }
}

/// The rig's pages on a phone, in the order of its foot.
pub(crate) const PHONE_PAGES: [Tab; 4] = [Tab::Signal, Tab::Switches, Tab::Macros, Tab::Browser];

/// The page a phone is on, `first` until one is picked, and what picks one: a
/// step of the browser's history each (`#switches`), so Back goes back a page.
fn use_phone_page(first: Tab) -> (Signal<Tab>, Callback<Tab>) {
    #[cfg(target_arch = "wasm32")]
    {
        use crate::address::{bar, word};
        let named = move || {
            let asked = bar::fragment();
            PHONE_PAGES.into_iter().find(|tab| word(*tab) == asked).unwrap_or(first)
        };
        let mut page = use_signal(named);
        let gone = use_callback(move |()| page.set(named()));
        let runtime = dioxus::core::Runtime::current();
        // Until this page goes: a set's rig is one of the pages gone back from.
        use_hook(move || {
            std::rc::Rc::new(bar::on_gone(move |_| {
                let _inside = dioxus::core::RuntimeGuard::new(runtime.clone());
                gone.call(());
            }))
        });
        let pick = use_callback(move |to: Tab| {
            if to != *page.peek() {
                bar::show_fragment(&word(to));
                page.set(to);
            }
        });
        (page, pick)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut page = use_signal(|| first);
        (page, use_callback(move |to: Tab| page.set(to)))
    }
}

/// The way out of the rig's pages on a phone, last at their foot.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct WayOut {
    pub name: &'static str,
    pub icon: launcher_view::I,
    pub to: EventHandler<()>,
}

/// The rig's pages on a phone, at its foot under a thumb.
#[component]
pub(crate) fn PhoneTabs(on: Tab, onpick: EventHandler<Tab>, out: Option<WayOut>) -> Element {
    rsx! {
        nav { "data-signal-tabs": "",
            style: "position:absolute; left:12px; right:12px; bottom:calc(14px + env(safe-area-inset-bottom, 0px)); height:54px; display:flex; padding:4px; box-sizing:border-box; border:1px solid #2c2c31; border-radius:27px; background:#1c1c1f;",
            for tab in PHONE_PAGES {
                button {
                    key: "{tab.name()}",
                    "data-signal-to": "{tab.name()}",
                    "aria-current": if tab == on { "page" } else { "false" },
                    style: format!(
                        "flex:1; min-width:0; padding:0; display:flex; flex-direction:column; align-items:center; justify-content:center; gap:3px; border:none; border-radius:23px; background:{}; color:{}; font:600 11px system-ui, sans-serif; cursor:pointer;",
                        if tab == on { "#17351f" } else { "transparent" },
                        if tab == on { "#4ade80" } else { "#9aa0aa" },
                    ),
                    onclick: move |_| onpick.call(tab),
                    launcher_view::Icon { name: launcher_view::tab_icon(tab), size: 20 }
                    span { "{tab.name()}" }
                }
            }
            if let Some(WayOut { name, icon, to }) = out {
                button {
                    "data-signal-to": "{name}",
                    style: "flex:1; min-width:0; padding:0; display:flex; flex-direction:column; align-items:center; justify-content:center; gap:3px; border:none; border-radius:23px; background:transparent; color:#9aa0aa; font:600 11px system-ui, sans-serif; cursor:pointer;",
                    onclick: move |_| to.call(()),
                    launcher_view::Icon { name: icon, size: 20 }
                    span { "{name}" }
                }
            }
        }
    }
}

/// One of Signal's pages over `profile`, played by the rig `started` here
/// (none: unplugged); `here` its sidebar's Load. `whole`: the rig's whole
/// screen (Signal's site, wider than a phone), else the tab's page.
#[component]
fn SignalPage(tab: Tab, profile: Profile, started: Option<Started>, here: RigHere, whole: bool) -> Element {
    use_context_provider(|| here.clone());
    let live = use_hook(|| {
        LiveRef(match &started {
            Some(now) => now
                .screen
                .get_or_init(|| {
                    let profile = now.profile.clone().unwrap_or_else(|| profile.clone());
                    Rc::new(Live::held(now.linked.clone(), now.place.clone(), profile).without(now.missing.clone()))
                })
                .clone(),
            None => Rc::new(Live::unplugged(profile.clone())),
        })
    });
    let sets = try_use_context::<ToSets>();
    if whole {
        let around = sets.map(|ToSets(to)| signal_live_view::Around::way_out("Setlists", to));
        return rsx! {
            div { "data-signal-whole": "", style: "position:absolute; inset:0; display:flex;",
                signal_live_view::SignalLive { live, around }
            }
        };
    }
    // Clear of the foot: in Signal the song's transport is over its tabs.
    let foot = if crate::product::get().app == launcher_model::navigation::App::Signal {
        142
    } else {
        96
    };
    rsx! { TabPage { tab, live, foot } }
}

/// The page of tab `tab` over the rig `live`, clear of a foot `foot` px tall.
#[component]
pub(crate) fn TabPage(tab: Tab, live: LiveRef, foot: u32) -> Element {
    rsx! {
        div { "data-signal-tab": "{tab.name()}", style: "position:absolute; inset:0; display:flex; padding:12px 12px {foot}px; box-sizing:border-box;",
            match tab {
                Tab::Switches => rsx! { signal_live_view::SignalSwitches { live } },
                Tab::Macros => rsx! { signal_live_view::SignalMacros { live } },
                Tab::Browser => rsx! { signal_live_view::SignalBrowser { live } },
                _ => rsx! { signal_live_view::SignalProfile { live } },
            }
        }
    }
}

/// Stop the worklet's rig and the link.
fn unload(started: &Started) {
    started.stopped.set(true);
    if let Some(engine) = &started.engine {
        engine.keep_inputs(Vec::new());
        (engine.forward())(
            &track::TrackAction::RemoveTrack {
                id: track::TrackId(SIGNAL_TRACK),
            }
            .into(),
        );
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(rig) = &started.rig {
        web::close(rig);
    }
}

/// The remembered choices, in this browser's storage (`localStorage`).
mod stored {
    use signal_live_view::RigMode;

    const MODE: &str = "signal.rig-mode";
    const ADDRESS: &str = "signal.live-address";
    const PASS: &str = "signal.live-pass";

    #[cfg(target_arch = "wasm32")]
    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    #[cfg(target_arch = "wasm32")]
    fn get(key: &str) -> Option<String> {
        storage()?.get_item(key).ok()?
    }

    #[cfg(target_arch = "wasm32")]
    fn set(key: &str, value: &str) {
        if let Some(storage) = storage() {
            // Blocked storage (a private window): the choice lasts this page.
            let _ = storage.set_item(key, value);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn get(_key: &str) -> Option<String> {
        None
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn set(_key: &str, _value: &str) {}

    pub fn mode() -> RigMode {
        if get(MODE).as_deref() == Some("live") {
            RigMode::Live
        } else {
            RigMode::Practice
        }
    }

    pub fn set_mode(mode: RigMode) {
        set(MODE, if mode == RigMode::Live { "live" } else { "practice" });
    }

    pub fn address() -> String {
        get(ADDRESS).unwrap_or_default()
    }

    /// The rig link's pass, as last typed here (a computer's on the same
    /// network or tailnet; never shown again).
    pub fn pass() -> String {
        get(PASS).unwrap_or_default()
    }

    pub fn set_live(address: &str, pass: &str) {
        set(ADDRESS, address);
        set(PASS, pass);
    }

    /// The browser's user agent.
    pub fn agent() -> Option<String> {
        #[cfg(target_arch = "wasm32")]
        {
            web_sys::window()?.navigator().user_agent().ok()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            None
        }
    }
}

/// Start `profile`'s rig in this page: the worklet, the input, the files
/// (the site's or Drive's), then the link carried.
///
/// # Errors
///
/// The module didn't load, the input was refused, the rig refused the profile.
#[cfg(target_arch = "wasm32")]
async fn start(profile: &Profile, library: Option<&Library>, engine: Option<crate::engine::EnginePlayer>) -> Result<Started, String> {
    let into = match &engine {
        Some(engine) => Some(engine.opened().await?),
        None => None,
    };
    let (rig, web::Made { rate, missing }) = web::start(profile, library, into.as_ref()).await?;
    if let Some(engine) = &engine {
        engine.keep_inputs(signal_track());
    }
    let linked = Arc::new(LinkedRig::new(
        &profile.rig_patches(),
        rate,
        Arc::new(studio_web_assembly::builtin_parameters),
    ));
    let started = Started {
        linked,
        screen: Rc::default(),
        place: "This browser".to_owned(),
        profile: None,
        missing,
        rig: Some(rig),
        stopped: Rc::default(),
        engine,
    };
    web::carry(started.clone());
    Ok(started)
}

#[cfg(not(target_arch = "wasm32"))]
async fn start(_profile: &Profile, _library: Option<&Library>, _engine: Option<crate::engine::EnginePlayer>) -> Result<Started, String> {
    Err("only a browser starts a rig this way".into())
}

/// The browser's dialog for the file `asked` for, and the one picked kept
/// here in its place. Whether one was.
///
/// # Errors
///
/// It isn't a file the block plays, or the browser didn't keep it.
#[cfg(target_arch = "wasm32")]
async fn choose(asked: &FileAsked) -> Result<bool, String> {
    let Some(bytes) = web::pick(asked.kind).await else {
        return Ok(false);
    };
    asked.plays(&bytes)?;
    if studio_web_assembly::choose_file(&asked.missing, bytes).await {
        Ok(true)
    } else {
        Err("this browser doesn't keep files (a private window?)".to_owned())
    }
}

#[cfg(not(target_arch = "wasm32"))]
async fn choose(_asked: &FileAsked) -> Result<bool, String> {
    Err("only a browser asks this way".into())
}

/// The input and its channel, from the worklet's rig (practice).
async fn use_input(started: &Started, device: &str, channel: u32) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    if let Some(rig) = &started.rig {
        return web::use_input(rig, device, channel).await;
    }
    let _ = (started, device, channel);
    Ok(())
}

async fn use_output(started: &Started, device: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(rig) = &started.rig {
        web::use_output(rig, device).await;
    }
    let _ = (started, device);
}

/// The round trip measured; false when no click came back.
async fn measure(started: &Started) -> Result<bool, String> {
    #[cfg(target_arch = "wasm32")]
    if let Some(rig) = &started.rig {
        return web::measure(rig).await;
    }
    let _ = started;
    Ok(false)
}

/// The practice panel as the worklet's rig says it now: the devices, the latency.
async fn refresh_practice(started: &Started, mut practice: Signal<Practice>) {
    #[cfg(target_arch = "wasm32")]
    if let Some(rig) = &started.rig {
        let (devices, latency) = (web::devices().await, web::latency(rig));
        let mut shown = practice.write();
        if let Some(devices) = devices {
            shown.inputs = devices
                .inputs
                .into_iter()
                .map(|device| AudioDevice {
                    label: device.shown(),
                    id: device.device_id,
                })
                .collect();
            shown.outputs = devices
                .outputs
                .into_iter()
                .map(|device| AudioDevice {
                    label: device.shown(),
                    id: device.device_id,
                })
                .collect();
        }
        if let Some(latency) = latency {
            shown.input = latency.input.map(|input| input.device_id);
            shown.channels = latency.channels;
            shown.channel = latency.channel;
            shown.output = latency.output.map(|output| output.device_id);
            shown.can_choose_output = latency.can_choose_output;
            shown.reported_ms = Some(latency.base_ms + latency.output_ms);
            shown.measured_ms = latency.measured_ms;
            shown.note = latency.note;
        }
        return;
    }
    let _ = (
        started,
        &mut practice,
        AudioDevice {
            id: String::new(),
            label: String::new(),
        },
    );
}

/// Into the machine's rig at `address` with `pass`.
async fn connect(address: &str, pass: &str) -> Result<Rc<Remote>, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let me = (js_sys::Math::random() * 9.0e15) as u64 + (1 << 32);
        let link = studio_web_assembly::RigLink::open(address, pass, me).await?;
        Ok(Rc::new(Remote {
            link,
            place: machine_of(address),
            closed: Cell::new(false),
        }))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (address, pass);
        Err("only a browser connects this way".into())
    }
}

/// Load (`true`: the machine's own profile) or unload, on the machine.
fn ask_remote(link: &Remote, load: bool) {
    #[cfg(target_arch = "wasm32")]
    {
        let dial = link.link.dial.borrow();
        if load {
            dial.load(serde_json::Value::Null)
        } else {
            dial.unload()
        };
        drop(dial);
        link.link.flush();
    }
    let _ = (link, load);
}

/// The link, until closed: about 30 times a second the pages' calls sent
/// and the machine's answers heard, its rig mirrored in `started`; a ping
/// a second for the control link's round trip. No screen owns it, so it
/// ends itself when the one it's shown on has gone.
fn carry_remote(link: Rc<Remote>, mut started: Signal<Option<Started>>, mut live: Signal<LiveLink>) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async move {
        use studio_web_assembly::Dialled;
        let mut tick = 0_u32;
        while !link.closed.get() {
            let changed = link.link.poll();
            if tick % 30 == 0 {
                link.link.ping();
            }
            if changed {
                let linked = link.link.dial.borrow().linked();
                let Ok(mut started) = started.try_write() else {
                    return link.closed.set(true);
                };
                *started = linked.map(|(linked, value)| Started {
                    linked,
                    screen: Rc::default(),
                    place: link.place.clone(),
                    profile: serde_json::from_value(value).ok(),
                    missing: Vec::new(),
                    rig: None,
                    stopped: Rc::default(),
                    engine: None,
                });
            }
            let state = match (link.link.ended(), link.link.dial.borrow().state()) {
                (Some(why), _) => LinkState::Failed(why),
                (None, Dialled::Waiting) => LinkState::Connecting,
                (None, Dialled::NoRig { failed: Some(why) }) => LinkState::Failed(format!("the Signal computer couldn't load: {why}")),
                (None, Dialled::NoRig { failed: None } | Dialled::Rig) => LinkState::Up {
                    control_ms: link.link.round_trip_ms(),
                },
            };
            let Ok(shown) = live.try_peek().map(|live| live.state == state) else {
                return link.closed.set(true);
            };
            if !shown {
                live.write().state = state.clone();
            }
            if matches!(state, LinkState::Failed(_)) && link.link.ended().is_some() {
                started.set(None);
                return;
            }
            tick = tick.wrapping_add(1);
            crate::browser::sleep(33).await;
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (link, &mut started, &mut live);
}

#[cfg(target_arch = "wasm32")]
mod web {
    //! The page's side of `apps/signal/web-assembly/js/signal_rig.js`.

    use std::cell::RefCell;
    use std::rc::Rc;

    use drive_access::{DocPath, DriveAccess as _};
    use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
    use serde::Deserialize;
    use signal_performance::{LiveRig as _, Profile};
    use studio_web_assembly::{LinkedRigState, RigCommand};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::{JsFuture, future_to_promise};

    use super::{Source, Started, signal_base, source_of};
    use crate::library::Library;

    fn said(why: JsValue) -> String {
        why.as_string()
            .or_else(|| why.dyn_ref::<js_sys::Error>().map(|error| String::from(error.message())))
            .unwrap_or_else(|| format!("{why:?}"))
    }

    /// `object.name(args…)`.
    pub fn call(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let method: Function = Reflect::get(object, &name.into())
            .map_err(said)?
            .dyn_into()
            .map_err(|_| format!("no {name}"))?;
        method.apply(object, &args.iter().collect::<Array>()).map_err(said)
    }

    /// `object.name(args…)`, awaited.
    async fn ask(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let promise: Promise = call(object, name, args)?
            .dyn_into()
            .map_err(|_| format!("{name} gave no promise"))?;
        JsFuture::from(promise).await.map_err(said)
    }

    fn json(value: &impl serde::Serialize) -> Result<JsValue, String> {
        js_sys::JSON::parse(&serde_json::to_string(value).map_err(|why| why.to_string())?).map_err(said)
    }

    fn read<T: for<'de> Deserialize<'de>>(value: &JsValue) -> Option<T> {
        serde_json::from_str(&js_sys::JSON::stringify(value).ok()?.as_string()?).ok()
    }

    /// The module at `url`, imported (the page's own `import()`).
    async fn import(url: &str) -> Result<JsValue, String> {
        let importer = Function::new_with_args("url", "return import(url)");
        let promise: Promise = importer
            .call1(&JsValue::NULL, &url.into())
            .map_err(said)?
            .dyn_into()
            .map_err(|_| "import gave no promise".to_owned())?;
        JsFuture::from(promise).await.map_err(said)
    }

    async fn rig_class() -> Result<JsValue, String> {
        let module = import(&format!("{}signal_rig.js", signal_base()))
            .await
            .map_err(|why| format!("Signal's rig isn't served here ({why})"))?;
        Reflect::get(&module, &"SignalRig".into()).map_err(said)
    }

    /// The bytes at `url` on this site; none when it isn't there.
    async fn site_bytes(url: &str) -> Option<JsValue> {
        let window = web_sys::window()?;
        let response: web_sys::Response = JsFuture::from(window.fetch_with_str(url)).await.ok()?.dyn_into().ok()?;
        if !response.ok() {
            return None;
        }
        JsFuture::from(response.array_buffer().ok()?).await.ok()
    }

    /// The file of `kind` a person picks in the browser's dialog; none when
    /// it's closed without one. Asked for as they press, or it isn't shown.
    pub async fn pick(kind: &str) -> Option<Vec<u8>> {
        let input = web_sys::window()?.document()?.create_element("input").ok()?;
        input.set_attribute("type", "file").ok()?;
        // A phone greys out an ending it doesn't know, without the second.
        let accept = if kind == "wav" {
            ".wav,audio/wav"
        } else {
            ".nam,application/octet-stream"
        };
        input.set_attribute("accept", accept).ok()?;
        let answered = Promise::new(&mut |done, _| {
            for event in ["change", "cancel"] {
                let _ = input.add_event_listener_with_callback(event, &done);
            }
        });
        input.dyn_ref::<web_sys::HtmlElement>()?.click();
        JsFuture::from(answered).await.ok()?;
        let file = Reflect::get_u32(&Reflect::get(&input, &"files".into()).ok()?, 0).ok()?;
        let bytes = ask(&file, "arrayBuffer", &[]).await.ok()?;
        Some(Uint8Array::new(&bytes).to_vec())
    }

    /// A path as a URL's path: each segment encoded (the captures' names have spaces and `+`).
    fn url_path(path: &str) -> String {
        path.split('/')
            .map(|segment| String::from(js_sys::encode_uri_component(segment)))
            .collect::<Vec<_>>()
            .join("/")
    }

    /// What loading a profile found: the context's rate, and the files its
    /// blocks name that aren't on the site or in Drive.
    pub struct Made {
        pub rate: u32,
        pub missing: Vec<String>,
    }

    /// The worklet's rig made, the instrument in, `profile` loaded with
    /// its files from the site or Drive.
    pub async fn start(profile: &Profile, library: Option<&Library>, engine: Option<&JsValue>) -> Result<(JsValue, Made), String> {
        let class = rig_class().await?;
        let options = Object::new();
        Reflect::set(&options, &"base".into(), &signal_base().into()).map_err(said)?;
        // In the engine's context, its output left for the engine to take.
        if let Some(engine) = engine {
            Reflect::set(&options, &"context".into(), &Reflect::get(engine, &"context".into()).map_err(said)?).map_err(said)?;
            Reflect::set(&options, &"connect".into(), &false.into()).map_err(said)?;
        }
        let rig = ask(&class, "create", &[options.into()])
            .await
            .map_err(|why| format!("No instrument: {why}"))?;
        let made = made(&rig, profile, library, engine).await;
        if made.is_err() {
            close(&rig);
        }
        Ok((rig, made?))
    }

    /// `rig` ended: its input, its module and its context let go of.
    pub fn close(rig: &JsValue) {
        // A close that fails leaves nothing playing: the input stops first.
        let _ = call(rig, "close", &[]);
    }

    async fn made(rig: &JsValue, profile: &Profile, library: Option<&Library>, engine: Option<&JsValue>) -> Result<Made, String> {
        if let Some(engine) = engine {
            call(engine, "mountSignal", &[rig.clone(), super::SIGNAL_INPUT.into()])?;
            if let Some(root) = web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.document_element())
            {
                let _ = root.set_attribute("data-signal-mounted", &super::SIGNAL_INPUT.to_string());
            }
        }
        // The input remembered here, else the default one.
        ask(rig, "useInput", &[])
            .await
            .map_err(|why| format!("no instrument input. Plug one in and let this page use the microphone ({why})"))?;
        let library = library.cloned();
        let missing: Rc<RefCell<Vec<String>>> = Rc::default();
        let gone = missing.clone();
        let fetch_bytes = Closure::<dyn FnMut(JsValue) -> Promise>::new(move |path: JsValue| {
            let (library, gone) = (library.clone(), gone.clone());
            future_to_promise(async move {
                let named = path.as_string().unwrap_or_default();
                // The one chosen here in its place first.
                if let Some(chosen) = studio_web_assembly::chosen_file(&named).await {
                    return Ok(Uint8Array::from(chosen.as_slice()).buffer().into());
                }
                // A file that isn't there: the block passes its sound through, and says so.
                let bytes = match source_of(&named) {
                    Source::Site(path) => site_bytes(&format!("{}{}", signal_base(), url_path(&path)))
                        .await
                        .unwrap_or(JsValue::NULL),
                    Source::Drive(path) => match (library, DocPath::new(&path)) {
                        (Some(library), Some(doc)) => match library.drive.read(&library.org, &doc).await {
                            Ok(bytes) => Uint8Array::from(bytes.as_slice()).buffer().into(),
                            Err(_) => JsValue::NULL,
                        },
                        _ => JsValue::NULL,
                    },
                };
                if bytes.is_null() {
                    gone.borrow_mut().push(named);
                }
                Ok(bytes)
            })
        });
        let loaded = ask(rig, "load", &[json(profile)?, fetch_bytes.as_ref().clone()]).await;
        // Kept for the rig's later loads of the same files.
        fetch_bytes.forget();
        loaded.map_err(|why| format!("The rig refused the profile: {why}"))?;
        let context = Reflect::get(rig, &"ctx".into()).map_err(said)?;
        let rate = Reflect::get(&context, &"sampleRate".into())
            .map_err(said)?
            .as_f64()
            .unwrap_or(48_000.0);
        Ok(Made {
            rate: rate as u32,
            missing: missing.take(),
        })
    }

    /// A device as `SignalRig.devices()` lists it.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Device {
        pub device_id: String,
        #[serde(default)]
        pub label: String,
    }

    impl Device {
        /// Its label; a browser that hides it (no permission yet) gets its id's start.
        pub fn shown(&self) -> String {
            if self.label.is_empty() {
                format!("Device {}", self.device_id.chars().take(6).collect::<String>())
            } else {
                self.label.clone()
            }
        }
    }

    #[derive(Deserialize)]
    pub struct Devices {
        pub inputs: Vec<Device>,
        pub outputs: Vec<Device>,
    }

    /// `rig.latency()`, as the panel needs it.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Latency {
        pub base_ms: f64,
        pub output_ms: f64,
        pub measured_ms: Option<f64>,
        pub channels: u32,
        pub channel: u32,
        pub input: Option<Device>,
        pub output: Option<Device>,
        #[serde(default)]
        pub can_choose_output: bool,
        pub note: Option<String>,
    }

    pub async fn devices() -> Option<Devices> {
        let class = rig_class().await.ok()?;
        read(&ask(&class, "devices", &[]).await.ok()?)
    }

    pub fn latency(rig: &JsValue) -> Option<Latency> {
        read(&call(rig, "latency", &[]).ok()?)
    }

    pub async fn use_input(rig: &JsValue, device: &str, channel: u32) -> Result<(), String> {
        let choice = Object::new();
        Reflect::set(&choice, &"deviceId".into(), &device.into()).map_err(said)?;
        Reflect::set(&choice, &"channel".into(), &channel.into()).map_err(said)?;
        ask(rig, "useInput", &[choice.into()]).await.map(drop)
    }

    pub async fn use_output(rig: &JsValue, device: &str) {
        let device: JsValue = if device.is_empty() { JsValue::UNDEFINED } else { device.into() };
        // A browser that can't choose says so in the panel already.
        let _ = ask(rig, "useOutput", &[device]).await;
    }

    /// Whether a click came back (the result's `ms` isn't null).
    pub async fn measure(rig: &JsValue) -> Result<bool, String> {
        let result = ask(rig, "measure", &[]).await?;
        Ok(Reflect::get(&result, &"ms".into()).is_ok_and(|ms| !ms.is_null() && !ms.is_undefined()))
    }

    /// The browser's part of the round trip, frames: measured, or what it
    /// says of its output (an input's it doesn't say).
    fn device_frames(rig: &JsValue, rate: u32) -> u32 {
        let ms = latency(rig).map_or(0.0, |says| says.measured_ms.unwrap_or(says.base_ms + says.output_ms));
        (ms / 1_000.0 * f64::from(rate)).round() as u32
    }

    /// The link, until unloaded: about 30 times a second the pages' calls
    /// sent in order; the rig's state 3 times a second and its latest
    /// frames (the tuner's) 10 times.
    pub fn carry(started: Started) {
        let Some(rig) = started.rig.clone() else { return };
        wasm_bindgen_futures::spawn_local(async move {
            let mut tick = 0_u32;
            while !started.stopped.get() {
                let mut commands = started.linked.take_outgoing();
                if tick % 10 == 0 {
                    commands.push(RigCommand::State);
                }
                if tick % 3 == 0 {
                    commands.push(RigCommand::Heard);
                }
                for command in commands {
                    let Ok(message) = json(&command) else { continue };
                    let Ok(answer) = ask(&rig, "command", &[message]).await else {
                        continue;
                    };
                    let Some(text) = js_sys::JSON::stringify(&answer).ok().and_then(|text| text.as_string()) else {
                        continue;
                    };
                    match command {
                        RigCommand::State => {
                            if let Ok(mut state) = serde_json::from_str::<LinkedRigState>(&text) {
                                state.round_trip_frames += device_frames(&rig, started.linked.rate());
                                started.linked.heard_state(&state);
                            }
                        }
                        RigCommand::Heard => {
                            if let Ok(frames) = serde_json::from_str::<Vec<f32>>(&text) {
                                started.linked.heard_frames(frames);
                            }
                        }
                        _ => {}
                    }
                }
                tick = tick.wrapping_add(1);
                crate::browser::sleep(33).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_factory_profile_names_its_captures_where_the_site_serves_them() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../signal/factory/profiles/Worship.json"))
            .expect("the factory profile");
        let profile = factory_profile(&text).expect("a profile");
        assert_eq!(profile.name, "Worship");
        let json = serde_json::to_string(&profile).expect("it writes");
        assert!(!json.contains("{captures}"));
        assert!(json.contains("factory/captures/Deluxe + AC30/"));
    }

    #[test]
    fn a_factory_file_comes_from_the_site_and_any_other_from_drive() {
        assert_eq!(
            source_of("factory/captures/Dumble ODS/Dumble ODS HiGain.nam"),
            Source::Site("factory/captures/Dumble ODS/Dumble ODS HiGain.nam".into())
        );
        assert_eq!(
            source_of("/captures/Amp/x.nam"),
            Source::Drive("Studio/Signal/captures/Amp/x.nam".into())
        );
    }

    #[test]
    fn a_machine_is_named_by_its_host() {
        assert_eq!(machine_of("wss://thebattleship.tail666c4b.ts.net:47713"), "thebattleship");
        assert_eq!(machine_of("ws://127.0.0.1:34963"), "127.0.0.1");
        assert_eq!(machine_of("wss://studio/"), "studio");
    }

    #[test]
    fn safari_windows_and_chrome_on_linux_are_told_what_they_add() {
        let safari =
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Safari/605.1.15";
        let chrome_mac =
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/153.0.0.0 Safari/537.36";
        let chrome_linux = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";
        let firefox_linux = "Mozilla/5.0 (X11; Linux x86_64; rv:161.0) Gecko/20100101 Firefox/161.0";
        assert!(browser_word(safari).expect("Safari").contains("100 ms"));
        assert_eq!(browser_word(chrome_mac), None);
        assert!(browser_word(chrome_linux).expect("Chrome on Linux").contains("Firefox"));
        assert_eq!(browser_word(firefox_linux), None);
        assert!(browser_word("Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:161.0) Gecko/20100101 Firefox/161.0").is_some());
    }
}
