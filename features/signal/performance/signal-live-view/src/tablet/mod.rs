//! Old Studio's tablet Perform screen (`guitar-ui/src/tablet/mod.rs`,
//! `TabletRemote`), on this rig: the frame — top bar, the sidebar (the
//! profile) beside the main area, the foot bar — with Perform's main area:
//! the chain where the routing grid was, and docked at its foot the
//! switches, or the FX row while a block is picked.
//!
//! Cut from the old layout: Build, Edit and Setup (their foot tabs too),
//! the macro bar and its toggle, the browser and its toggle, the sidebar's
//! Preset and Setlist modes and its browser, TONE3000 and captures, the
//! gig's performer screen, the switches' Full / Compact / Hidden menu and
//! its stored mode, the FX row's preset bar.

pub mod audio;
mod block_menu;
mod browser;
mod build;
#[allow(dead_code)]
pub mod colors;
pub(crate) use block_faces::binding as face_binding;
pub(crate) use routing::slot_after;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod faces;
#[cfg(not(target_arch = "wasm32"))]
mod frame_face;
pub(crate) mod fx_row;
mod keys;
mod macros;
mod marks;
#[allow(dead_code)]
pub mod menu;
mod module_menu;
mod prefs;
mod preset_bar;
mod routing;
#[allow(dead_code)]
mod routing_canvas;
#[allow(dead_code)]
mod shell;
pub mod sidebar;
mod song_scope;
pub mod song_stacks;
mod stage;
pub mod status;
#[allow(dead_code)]
mod switches;
mod take;
#[allow(dead_code)]
pub mod tokens;
mod topbar;
mod tuner;
#[cfg(target_arch = "wasm32")]
mod web_face;

use std::{rc::Rc, time::Duration};

use dioxus::prelude::*;

pub use self::prefs::{PrefsHost, ViewPrefs};
#[cfg(not(target_arch = "wasm32"))]
pub use self::shell::use_block_faces;
use self::shell::{Dock, Frame, Group, Main, Middle, Rule, Sidebar, ink};
pub use self::shell::{FootBar, FootButton, WindowButtons, WindowDrag, drag_window, window_buttons};
use self::tokens::*;
use crate::adapter::{Live, Rig};

/// Where the routing grid looks for its block faces' manifest
/// (`rig-faces/faces.json`): `SIGNAL_FRAME_DIR` (the developer's override),
/// else the app's bundled `signal-frame` folder (macOS's
/// `Contents/Resources`, Linux's `lib/Signal`, an iOS app's own folder),
/// else nowhere (no faces: every block wears its glyph).
#[cfg(not(target_arch = "wasm32"))]
fn faces_dir() -> std::path::PathBuf {
    let program = std::env::current_exe().ok().and_then(|exe| exe.canonicalize().ok());
    found_faces_dir(std::env::var_os("SIGNAL_FRAME_DIR").map(Into::into), program.as_deref())
}

/// [`faces_dir`]'s choice, given the variable and the program's path.
#[cfg(not(target_arch = "wasm32"))]
fn found_faces_dir(variable: Option<std::path::PathBuf>, program: Option<&std::path::Path>) -> std::path::PathBuf {
    if let Some(set) = variable.filter(|set| !set.as_os_str().is_empty()) {
        return set;
    }
    let folder = program.and_then(std::path::Path::parent);
    ["../Resources/signal-frame", "../lib/Signal/signal-frame", "signal-frame"]
        .into_iter()
        .filter_map(|inside| folder.map(|folder| folder.join(inside)))
        .find(|bundled| bundled.join("rig-faces").join("faces.json").is_file())
        .unwrap_or_default()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod faces_dir_tests {
    use std::path::{Path, PathBuf};

    use super::found_faces_dir;

    fn bundle(root: &Path, inside: &str) -> PathBuf {
        let program = root.join("Signal.app/Contents/MacOS/signal");
        let faces = root.join("Signal.app/Contents").join(inside).join("rig-faces");
        std::fs::create_dir_all(program.parent().expect("MacOS")).expect("the program's folder");
        std::fs::create_dir_all(&faces).expect("faces folder");
        std::fs::write(faces.join("faces.json"), "{}").expect("manifest");
        program
    }

    #[test]
    fn the_variable_wins_over_the_bundle() {
        let root = std::env::temp_dir().join(format!("signal-faces-var-{}", std::process::id()));
        let program = bundle(&root, "MacOS/../Resources/signal-frame");
        assert_eq!(
            found_faces_dir(Some("/dev/faces".into()), Some(&program)),
            PathBuf::from("/dev/faces")
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn the_bundles_resources_are_found() {
        let root = std::env::temp_dir().join(format!("signal-faces-res-{}", std::process::id()));
        let program = bundle(&root, "Resources/signal-frame");
        assert_eq!(
            found_faces_dir(None, Some(&program)),
            program.parent().expect("folder").join("../Resources/signal-frame")
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn without_either_there_are_no_faces() {
        assert_eq!(found_faces_dir(Some(PathBuf::new()), None), PathBuf::new());
        assert_eq!(found_faces_dir(None, Some(Path::new("/nowhere/signal"))), PathBuf::new());
    }
}

/// The rig, as a prop (never changes, so always equal).
#[derive(Clone)]
pub struct LiveRef(pub Rc<Live>);

impl PartialEq for LiveRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What the app around the screen lends it, for a screen that is the whole
/// window (Signal, the app): the way out and its own status. Without it
/// the screen is the rig's alone, as a panel of Session has it.
#[derive(Clone, PartialEq)]
pub struct Around {
    /// The way out, a button at the foot bar's left: its name and its press.
    pub way_out: Option<(&'static str, EventHandler<()>)>,
    /// The window is narrow (a tablet held upright): the top bar keeps to
    /// what a player reads at a glance.
    pub narrow: bool,
    /// The sidebar's Setlist tab, the app's: the set and where Session is in
    /// it. Without it the sidebar is the profile alone.
    pub setlist: Option<Element>,
    /// The app's status, in the top bar beside the mode tabs: where it runs,
    /// the link, the song Session plays.
    pub status: Element,
    /// The song strip under the top bar, across the screen (old Signal's
    /// gig "progress" slot): the app's.
    pub strip: Option<Element>,
    /// The engine's status, the app's: its mode, link and what it follows,
    /// for the top bar's icons at its right.
    pub engine: Option<status::EngineStatus>,
    /// The song's chart for the middle (Chart), and its controls for the
    /// foot bar while it's there: the app's.
    pub chart: Option<(Element, Element)>,
    /// The song's arrangement for the middle (Arrangement): the app's;
    /// none: a placeholder (the shared arrangement comes from
    /// `song-arrangement`, built on another branch).
    pub arrangement: Option<Element>,
    /// The set open, for a Song switch: the song on and the press that
    /// goes to the next. None: no set open (the switch is dark).
    pub song: Option<SongSwitch>,
    /// Program mode's host: whether Signal follows another system now,
    /// and the app's `program` (a patch into the section the show is in).
    pub program: Option<ProgramHost>,
    /// The player's layout choices, kept by the app across starts. None:
    /// the defaults, kept for this run only.
    pub prefs: Option<PrefsHost>,
    /// Load the rig of this profile's name (a new one made in Build), as
    /// the rig chooser does: the app's.
    pub load_rig: Option<EventHandler<String>>,
    /// The player's own keys (`keys.json` in Signal's home: a key-bindings
    /// profile), replacing the defaults of the commands it binds.
    pub keys: Option<String>,
    /// The song on, its overrides of the profile's sounds and where an
    /// edit of them goes: the app's. None: no song on (edits go to the
    /// profile).
    pub overrides: Option<crate::adapter::SongOverridesNow>,
    /// The song's tempo now, quarter notes a minute: the app's. What the FX
    /// row's panels follow; none: the rig's own (tapped).
    pub tempo: Option<f64>,
}

impl Around {
    /// The rig's screen alone, with a way out of it.
    #[must_use]
    pub fn way_out(name: &'static str, press: EventHandler<()>) -> Around {
        Around {
            way_out: Some((name, press)),
            narrow: false,
            setlist: None,
            status: rsx! {},
            strip: None,
            engine: None,
            chart: None,
            arrangement: None,
            song: None,
            program: None,
            prefs: None,
            load_rig: None,
            keys: None,
            overrides: None,
            tempo: None,
        }
    }
}

/// The song's tempo as the screen's root keeps it ([`Around::tempo`]).
#[derive(Clone, Copy)]
pub(crate) struct SongTempo(pub Signal<Option<f64>>);

/// The keys in use, for the screen's tooltips ([`keys::hint`]).
#[derive(Clone, Copy)]
pub(crate) struct SignalKeys(pub Signal<key_bindings::KeyBindings>);

/// A file to choose on this computer, for the blocks that play without theirs.
#[derive(Clone)]
pub struct FileAsked {
    /// The file that isn't there, as the rig names it.
    pub missing: String,
    /// What it may be (`nam`, `wav`).
    pub kind: &'static str,
    /// Given the one chosen, or why it can't be used, which may be after its
    /// asker is gone from the screen. A page has no paths: it keeps the
    /// file's bytes as `missing`, and says only what's wrong.
    pub chosen: Rc<dyn Fn(Result<std::path::PathBuf, String>)>,
}

impl FileAsked {
    /// Whether `bytes` are a file its block plays: an amp's capture (`nam`)
    /// or a cabinet's sound (`wav`).
    ///
    /// # Errors
    ///
    /// They aren't: what to say about it.
    pub fn plays(&self, bytes: &[u8]) -> Result<(), String> {
        if self.kind == "wav" {
            return if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
                Ok(())
            } else {
                Err("that isn't a WAV file".to_owned())
            };
        }
        let model = serde_json::from_slice::<serde_json::Value>(bytes).unwrap_or_default();
        match model.get("architecture").and_then(serde_json::Value::as_str) {
            // Known, and not played (`valverig_nam`).
            Some(old @ ("ConvNet" | "Linear")) => Err(format!("a capture of the old kind {old} doesn't play here")),
            Some(_) => Ok(()),
            None => Err("that isn't an amp capture (.nam)".to_owned()),
        }
    }
}

/// Asks for a file: the app's own dialog, lent as a context where it has one.
#[derive(Clone, Copy, PartialEq)]
pub struct AskFile(pub Callback<FileAsked>);

/// The playing patch's blocks whose file isn't on this machine, looked for
/// again as the rig is edited.
fn use_missing(rig: &Rig) -> Memo<Vec<crate::rig::Missing>> {
    let (profile, files) = (rig.profile, rig.live.files.clone());
    use_memo(move || crate::rig::missing(&profile.read(), |path| files.has(path)))
}

/// A command's keys as this computer writes them, for a tooltip ("" when
/// none, or no screen).
pub(crate) fn key_hint(command: keys::Command) -> String {
    try_consume_context::<SignalKeys>()
        .map(|k| keys::hint(&k.0.peek(), command, keys::on_mac()))
        .unwrap_or_default()
}

/// `label` with `command`'s keys after it, as a tooltip says it.
pub(crate) fn with_keys(label: &str, command: keys::Command) -> String {
    match key_hint(command) {
        hint if hint.is_empty() => label.to_owned(),
        hint => format!("{label} ({hint})"),
    }
}

/// The app's loading of a rig by its profile's name, lent to Build.
#[derive(Clone, Copy)]
pub(crate) struct LoadRig(pub EventHandler<String>);

/// The window's size in points before it's measured, when the host knows
/// it (a shot: a headless window reports none): a root context.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InitialWindow(pub f64, pub f64);

/// What program mode needs of the app.
#[derive(Clone, PartialEq)]
pub struct ProgramHost {
    /// Following another system's playback (`Tick.source` is some).
    pub following: bool,
    pub program: Callback<String, Result<(), String>>,
}

#[derive(Clone, Copy)]
pub(crate) struct ProgramNow(pub Signal<Option<ProgramHost>>);

/// Program mode's host now (none: the app lends none).
pub(crate) fn program_now() -> Option<ProgramHost> {
    try_consume_context::<ProgramNow>().and_then(|program| program.0.peek().clone())
}

/// Whether program mode can be on: following another system (else why not).
pub(crate) fn program_ready() -> Result<(), &'static str> {
    match try_consume_context::<ProgramNow>().and_then(|program| program.0.read().clone()) {
        Some(host) if host.following => Ok(()),
        Some(_) => Err("Program needs Signal following another system's playback"),
        None => Err("Program isn't here"),
    }
}

/// A Song switch's song: its title, and the app's next song.
#[derive(Clone, PartialEq)]
pub struct SongSwitch {
    pub title: Option<String>,
    pub next: EventHandler<()>,
}

/// The set's song for the Song switch, as the screen's root keeps it.
#[derive(Clone, Copy)]
pub(crate) struct SongNow(pub Signal<Option<SongSwitch>>);

/// The Song switch's song now (none: no set open, or no screen).
pub(crate) fn song_now() -> Option<SongSwitch> {
    try_consume_context::<SongNow>().and_then(|song| song.0.read().clone())
}

/// Panic: the rig on screen, and whatever else sounds beside it.
fn panic_all(rig: &Rig) {
    rig.panic();
    if let Some(also) = try_consume_context::<crate::AlsoPanic>() {
        also.0.call(());
    }
}

/// What the middle holds, one at a time (old Signal's foot bar group).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainView {
    Chart,
    Routing,
    Browser,
    Arrangement,
}

/// Signal Live's whole screen, filling what it's put in: the top bar, the
/// sidebar (the profile) beside the main area (the macro bar, the block
/// view or the browser, the tuner over them), the switches or the FX row
/// docked at its foot, the foot bar.
#[component]
pub fn SignalLive(live: LiveRef, #[props(default)] around: Option<Around>) -> Element {
    rsx! {
        div { "data-signal-live": "screen", style: "position:relative; flex:1; width:100%; height:100%; display:flex;",
            Root { live, around }
        }
    }
}

/// The rig as it's played, for a phone held upright: what plays, the
/// tempo, the tuner, Panic and the switches ([`stage::PhoneStage`]),
/// filling what it's put in.
#[component]
pub fn SignalSwitches(live: LiveRef) -> Element {
    rsx! {
        PhoneRig { live, stage::PhoneStage {} }
    }
}

/// The macros for a phone held upright ([`macros::PhoneMacros`]), the
/// switches cut down under them (both rows, in reach while turning).
#[component]
pub fn SignalMacros(live: LiveRef) -> Element {
    rsx! {
        PhoneRig { live,
            div { style: "flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; gap: 10px;",
                macros::PhoneMacros {}
                switches::MiniSwitches {}
            }
        }
    }
}

/// The sidebar for a phone held upright: the profile loaded, every stack
/// and the patch it plays, a tap to play one ([`sidebar::ProfileView`],
/// Perform's sidebar), filling what it's put in.
#[component]
pub fn SignalProfile(live: LiveRef) -> Element {
    rsx! {
        PhoneRig { live,
            div { "data-signal-live": "profile", style: "flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; border-radius: 12px; overflow: hidden;",
                sidebar::ProfileView {}
            }
        }
    }
}

/// The browser for a phone: patches, profiles and captures, searched
/// across ([`browser::Browser`], Perform's), filling what it's put in.
#[component]
pub fn SignalBrowser(live: LiveRef) -> Element {
    rsx! {
        PhoneRig { live,
            div { "data-signal-live": "browser", style: "flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; border-radius: 12px; overflow: hidden;",
                browser::Browser { on_close: None }
            }
        }
    }
}

/// The rig with no page of it up (Home, a phone's setlist): the pedal and
/// the songs' patch changes still play it. Draws nothing.
#[component]
pub fn SignalKept(
    live: LiveRef,
    /// The set's song, for a Song switch pressed with the foot.
    #[props(default)]
    song: Option<SongSwitch>,
    /// The song on's overrides: what a Boost flips and a Panic keeps.
    #[props(default)]
    overrides: Option<crate::adapter::SongOverridesNow>,
) -> Element {
    let rig = use_hook(|| Rig::new(live.0.clone()));
    let mut next = use_context_provider(|| SongNow(Signal::new(None))).0;
    if *next.peek() != song {
        next.set(song);
    }
    let mut on = rig.song;
    let said = |song: &Option<crate::adapter::SongOverridesNow>| song.as_ref().map(|song| (song.title.clone(), song.overrides.clone()));
    if said(&on.peek()) != said(&overrides) {
        on.set(overrides);
    }
    use_future(move || {
        let rig = rig.clone();
        async move {
            loop {
                futures_timer::Delay::new(Duration::from_millis(100)).await;
                rig.tick();
            }
        }
    });
    rsx! {}
}

/// A phone page's rig: the rig as Signal Live's screen has it (its context,
/// ticking) and the macros' drags forwarded from here.
#[component]
fn PhoneRig(live: LiveRef, children: Element) -> Element {
    let rig = use_context_provider(|| Rig::new(live.0.clone()));
    use_future(move || {
        let rig = rig.clone();
        async move {
            loop {
                futures_timer::Delay::new(Duration::from_millis(100)).await;
                rig.tick();
            }
        }
    });
    let bus = signal_widgets::drag_bus::DragBus::provide();
    rsx! {
        div { style: "flex: 1; min-width: 0; min-height: 0; display: flex;",
            onpointermove: move |e| bus.root_move(&e),
            onpointerup: move |e| bus.root_up(&e),
            onpointercancel: move |e| bus.root_up(&e),
            {children}
        }
    }
}

#[component]
fn Root(live: LiveRef, around: Option<Around>) -> Element {
    let rig = use_context_provider(|| Rig::new(live.0.clone()));
    // The Song switch's song, kept where the rig's presses (the pedal's
    // too, from the tick) find it.
    let mut song = use_context_provider(|| SongNow(Signal::new(None))).0;
    let lent = around.as_ref().and_then(|around| around.song.clone());
    if *song.peek() != lent {
        song.set(lent);
    }
    let mut tempo = use_context_provider(|| SongTempo(Signal::new(None))).0;
    let lent = around.as_ref().and_then(|around| around.tempo);
    if *tempo.peek() != lent {
        tempo.set(lent);
    }
    // The song on's overrides, laid on what the FX row shows; a new song
    // starts with edits going to the profile.
    let lent = around.as_ref().and_then(|around| around.overrides.clone());
    let same = |a: &Option<crate::adapter::SongOverridesNow>| {
        a.as_ref().map(|s| (&s.title, &s.overrides)) == lent.as_ref().map(|s| (&s.title, &s.overrides))
    };
    if !same(&rig.song.peek()) {
        let (mut song_on, mut scope) = (rig.song, rig.scope);
        if rig.song.peek().as_ref().map(|s| &s.title) != lent.as_ref().map(|s| &s.title) {
            scope.set(crate::adapter::EditScope::Profile);
        }
        song_on.set(lent);
    }
    let mut program = use_context_provider(|| ProgramNow(Signal::new(None))).0;
    let lent = around.as_ref().and_then(|around| around.program.clone());
    if *program.peek() != lent {
        program.set(lent);
    }
    let ticking = rig.clone();
    use_future(move || {
        let rig = ticking.clone();
        async move {
            loop {
                futures_timer::Delay::new(Duration::from_millis(100)).await;
                rig.tick();
            }
        }
    });
    // The drags the macro bar starts, forwarded from the root.
    let bus = signal_widgets::drag_bus::DragBus::provide();
    // The menus' popup layer (the preset bar's ⋯, the setlist's menus).
    let popups = signal_widgets::PopupHost::provide();
    crate::keys_back::use_keys_back_after(move || popups.is_open());
    // The window's size, which menus keep inside (old Signal's host gave
    // it): the screen's own, measured when it's laid out and on a resize.
    let mut size = use_signal(|| try_consume_context::<InitialWindow>().map_or((0.0_f64, 0.0_f64), |known| (known.0, known.1)));
    use_context_provider(|| shell::WindowSize(size));
    rsx! {
        div { style: "position: relative; flex: 1; width: 100%; height: 100%; display: flex;",
            onmounted: move |e| {
                let el = e.data();
                spawn(async move {
                    // A window that measures nothing (a headless one) keeps
                    // the size it was told.
                    if let Ok(rect) = el.get_client_rect().await
                        && rect.max_x() > 0.0
                    {
                        size.set((rect.max_x(), rect.max_y()));
                    }
                });
            },
            onresize: move |e| {
                if let Ok(rect) = e.get_border_box_size()
                    && rect.width > 0.0
                {
                    size.set((rect.width, rect.height));
                }
            },
            onpointermove: move |e| bus.root_move(&e),
            onpointerup: move |e| bus.root_up(&e),
            onpointercancel: move |e| bus.root_up(&e),
            TabletRemote { around }
        }
    }
}

#[component]
fn TabletRemote(around: Option<Around>) -> Element {
    let rig = use_context::<Rig>();
    let mut sidebar = use_signal(|| true);
    let mut docked = use_signal(|| true);
    // The FX row: the picked block's controls, in the switches' place — a
    // block picked brings it up, nothing picked puts the switches back.
    let mut fx_on = use_signal(|| false);
    let selected = rig.selected;
    let mut was_picked = use_signal(|| false);
    use_effect(move || {
        let picked = selected().is_some();
        if picked == *was_picked.peek() {
            return;
        }
        was_picked.set(picked);
        fx_on.set(picked);
        docked.set(!picked);
    });
    // The macro bar along the top of the main area.
    let mut macros = use_signal(|| true);
    // Build (the profile made on the screen) or Perform.
    let mut building = use_signal(|| false);
    // A phone's window, once measured: the sidebar and the macros start
    // put away where they'd leave the main area too little (each a tap
    // back), decided once.
    let mut fitted = use_signal(|| false);
    use_effect(move || {
        let Some(size) = try_consume_context::<shell::WindowSize>() else {
            return;
        };
        let (width, height) = size.0();
        if *fitted.peek() || width <= 0.0 {
            return;
        }
        fitted.set(true);
        let (side, bar) = phone_fit(width, height, f64::from(shell::sidebar_w()));
        if !side {
            sidebar.set(false);
        }
        if !bar {
            macros.set(false);
        }
    });
    let toast = rig.toast.read().clone();
    let letting_go = rig.clone();
    let (status, way_out, narrow, setlist, strip, engine, chart, arrangement, kept, own_keys) = match around {
        Some(Around {
            way_out,
            narrow,
            setlist,
            status,
            strip,
            engine,
            chart,
            arrangement,
            song: _,
            program: _,
            prefs,
            load_rig,
            keys: own_keys,
            overrides: _,
            tempo: _,
        }) => {
            if let Some(load) = load_rig {
                provide_context(LoadRig(load));
            }
            (status, way_out, narrow, setlist, strip, engine, chart, arrangement, prefs, own_keys)
        }
        None => (rsx! {}, None, false, None, None, None, None, None, None, None),
    };
    // The keys: the defaults, and the player's own over them.
    let key_map = use_context_provider(|| {
        let own = own_keys.as_deref().and_then(|text| {
            serde_json::from_str::<key_bindings::Profile>(text)
                .inspect_err(|why| tracing::warn!(%why, "signal: keys.json doesn't read"))
                .ok()
        });
        SignalKeys(Signal::new(keys::bindings(own.as_ref())))
    });
    // The layout choices: the app's at the start, each change handed back.
    let mut prefs = use_signal(|| kept.as_ref().map(|kept| kept.now).unwrap_or_default());
    let keep = kept.map(|kept| kept.on_change);
    let mut change_prefs = move |change: &dyn Fn(&mut ViewPrefs)| {
        let mut next = *prefs.peek();
        change(&mut next);
        prefs.set(next);
        if let Some(keep) = keep {
            keep.call(next);
        }
    };
    let has_chart = chart.is_some();
    let has_strip = strip.is_some();
    // A phone upright with a block open: the block takes the screen.
    let phone_full = fx_on() && !building() && rig.replacing.read().is_none() && fx_row::phone_full(main_width(sidebar()), window_height());
    // The rig's routing first (the owner's, 2026-12-16); the chart is a press away.
    let mut middle = use_signal(|| MainView::Routing);
    let mut on_stage = use_signal(|| false);
    // A slot tapped that takes a capture: the browser, to pick one.
    let (filling, replacing) = (rig.filling, rig.replacing);
    use_effect(move || {
        if filling.read().is_some() || replacing.read().is_some() {
            building.set(false);
            middle.set(MainView::Browser);
        }
    });
    let (chart_view, chart_tools) = match chart {
        Some((view, tools)) => (Some(view), Some(tools)),
        None => (None, None),
    };
    // The sidebar's tab: the profile (the switches' own), or the set.
    // On the set when one is open: a show is played from it.
    let has_setlist = setlist.is_some();
    let mut side_mode = use_signal(|| if has_strip { 2_u32 } else { 1 });
    let mut set_open = use_signal(|| has_strip);
    if *set_open.peek() != has_strip {
        set_open.set(has_strip);
        if has_strip {
            side_mode.set(2);
        }
    }
    // Build opens on the rig's patches; the set is a press away there too.
    let build_side = use_signal(|| 1_u32);
    let side = if building() { build_side } else { side_mode };
    let setlist_shown = has_setlist && side() == 2;
    rsx! {
        Frame {
            onkeydown: {
                let rig = rig.clone();
                move |e: KeyboardEvent| {
                    let held = e.modifiers();
                    if on_stage() && e.key().to_string() == "Escape" {
                        e.prevent_default();
                        on_stage.set(false);
                        return;
                    }
                    // Every key of Signal's holds a modifier: plain typing
                    // (a name being entered) passes through.
                    if !(held.ctrl() || held.meta() || held.alt()) {
                        return;
                    }
                    let modifiers = key_bindings::Modifiers { ctrl: held.ctrl(), alt: held.alt(), shift: held.shift(), meta: held.meta() };
                    let Some(chord) = key_bindings::Chord::from_key(&e.key().to_string(), modifiers) else { return };
                    let Some(command) = keys::command(&key_map.0.peek(), chord) else { return };
                    // Elsewhere text may be copied.
                    if matches!(command, keys::Command::Block(_)) && (building() || middle() != MainView::Routing) {
                        return;
                    }
                    e.prevent_default();
                    let mut view = |to: MainView| {
                        on_stage.set(false);
                        building.set(false);
                        middle.set(to);
                    };
                    match command {
                        keys::Command::Undo => {
                            rig.undo();
                        }
                        keys::Command::Save => rig.save_to_library(),
                        keys::Command::Block(act) => {
                            let picked = rig.selected.peek().clone();
                            if let Some(id) = picked {
                                block_menu::run(&rig, &id, act);
                            }
                        }
                        keys::Command::Redo => {
                            rig.redo();
                        }
                        keys::Command::NewPatch => build::new_empty_patch(&rig),
                        keys::Command::Duplicate => build::duplicate_playing(&rig),
                        keys::Command::NewStack => build::new_stack(&rig),
                        keys::Command::Perform => {
                            on_stage.set(false);
                            building.set(false);
                        }
                        keys::Command::Build => {
                            on_stage.set(false);
                            building.set(true);
                        }
                        keys::Command::Stage => on_stage.toggle(),
                        keys::Command::Panic => panic_all(&rig),
                        keys::Command::Chart if has_chart => view(MainView::Chart),
                        keys::Command::Chart => {}
                        keys::Command::Routing => view(MainView::Routing),
                        keys::Command::Browser => view(MainView::Browser),
                        keys::Command::Arrangement => view(MainView::Arrangement),
                        keys::Command::ProgressBar => change_prefs(&|p: &mut ViewPrefs| p.strip_shown = !p.strip_shown),
                    }
                }
            },
            if on_stage() {
                stage::Stage { on_close: move |()| on_stage.set(false) }
            } else {
            topbar::TopBar {
                sidebar: sidebar(),
                on_sidebar: move |()| sidebar.toggle(),
                status,
                narrow,
                engine,
                mode: if setlist_shown { 2 } else { 1 },
                has_setlist,
                on_mode: move |mode: u32| {
                    if mode == 1 || (mode == 2 && has_setlist) {
                        let mut side = side;
                        side.set(mode);
                    }
                },
                prefs: prefs(),
                has_strip,
                on_prefs: move |next: ViewPrefs| change_prefs(&|p: &mut ViewPrefs| *p = next),
            }
            if let (true, false, Some(strip)) = (prefs().strip_shown, phone_full, strip) {
                {strip}
            }
            Middle {
                if sidebar() {
                    Sidebar {
                        div { style: "flex: 1; min-height: 0; display: flex; flex-direction: column;",
                            if let (true, Some(setlist)) = (setlist_shown, setlist.clone()) {
                                {setlist}
                            } else if building() {
                                build::BuildSide {}
                            } else {
                                sidebar::ProfileView {}
                            }
                        }
                    }
                }
                Main {
                    // The macros along the top: what you turn while playing.
                    if macros() && !building() && !phone_full {
                        div { style: "flex-shrink: 0; position: relative; z-index: 4; border-bottom: 1px solid #000;",
                            macros::TouchMacroBar {}
                        }
                    }
                    // A phone upright with a block open: the block is the screen.
                    div { style: "position: relative; flex: 1; min-height: 0; display: {pick(phone_full, \"none\", \"flex\")}; flex-direction: column;",
                        match middle() {
                            _ if building() => rsx! { div { "data-signal-middle": "build", style: "flex: 1; min-height: 0; display: flex;", build::BuildMain {} } },
                            MainView::Browser => rsx! { div { style: "flex: 1; min-height: 0;", browser::Browser { on_close: move |()| middle.set(MainView::Routing) } } },
                            MainView::Chart if chart_view.is_some() => rsx! { div { "data-signal-middle": "chart", style: "flex: 1; min-height: 0; display: flex;", {chart_view.clone()} } },
                            MainView::Arrangement => rsx! {
                                div { "data-signal-middle": "arrangement", style: "flex: 1; min-height: 0; display: flex;",
                                    if let Some(arrangement) = arrangement.clone() {
                                        {arrangement}
                                    } else {
                                        div { style: "flex: 1; display: flex; align-items: center; justify-content: center; background: {MAIN}; color: {INK_3}; font-family: {FONT}; font-size: 14px;",
                                            "No song"
                                        }
                                    }
                                }
                            },
                            MainView::Chart | MainView::Routing => rsx! { div { "data-signal-middle": "routing", style: "flex: 1; min-height: 0;", routing::Routing {} } },
                        }
                        if rig.tuner.read().shown {
                            tuner::TunerOverlay {}
                        }
                    }
                    if fx_on() {
                        Dock { fx_row::FxRow { main_width: main_width(sidebar()), window_h: window_height(), on_done: move |()| fx_on.set(false) } }
                    } else if docked() {
                        // Collapsed by default, as old Signal's iPad had them
                        // under the chart (its `TouchSwitches` Compact: both
                        // rows, 38 + 58), the owner's reference (2026-12-12);
                        // full (Normal) by the player's choice.
                        Dock {
                            switches::SwitchesDock {
                                collapsed: prefs().switches_collapsed,
                                on_collapsed: move |collapsed: bool| change_prefs(&|p: &mut ViewPrefs| p.switches_collapsed = collapsed),
                            }
                        }
                    }
                }
            }
            TabletFoot {
                way_out,
                narrow,
                building: building(),
                on_building: move |on: bool| building.set(on),
                on_stage: move |()| on_stage.set(true),
                middle: middle(),
                has_chart,
                on_middle: move |to: MainView| {
                    // Browser pressed again: back to the routing, as it toggled.
                    let next = if to == MainView::Browser && middle() == MainView::Browser { MainView::Routing } else { to };
                    middle.set(next);
                },
                chart_tools: chart_tools.filter(|_| middle() == MainView::Chart),
                macros: macros(),
                on_macros: move |()| macros.toggle(),
                switches: docked(),
                on_switches: move |()| {
                    docked.toggle();
                    if docked() {
                        fx_on.set(false);
                        letting_go.select(None);
                    }
                },
                fx: fx_on(),
                on_fx: move |()| {
                    fx_on.toggle();
                    if fx_on() {
                        docked.set(false);
                    }
                },
            }
            }
            signal_widgets::PopupLayer {}
            if let Some((text, _)) = toast {
                div { "data-signal-toast": "{text}", style: "position: absolute; left: 0; right: 0; top: 64px; z-index: 70; display: flex; justify-content: center; pointer-events: none;",
                    div { style: "padding: 14px 24px; border-radius: {R_MD}; background: {SHEET_2}; border: 1px solid {RULE_STRONG}; color: {INK}; font-size: 17px; font-weight: 700; box-shadow: 0 8px 24px rgba(0,0,0,0.5);", "{text}" }
                }
            }
        }
    }
}

// ── Foot bar ───────────────────────────────────────────────────────────────

/// Under this main-area width (pt) the sidebar starts put away.
pub const SIDEBAR_LEAVES_AT_LEAST: f64 = 460.0;
/// Under this window height (pt) the macro bar starts put away.
pub const MACROS_BELOW_HEIGHT: f64 = 560.0;

/// Whether a window `width` × `height` starts with the sidebar (`side_w`
/// wide) and the macro bar out: `(sidebar, macros)`.
#[must_use]
pub fn phone_fit(width: f64, height: f64, side_w: f64) -> (bool, bool) {
    (width - side_w >= SIDEBAR_LEAVES_AT_LEAST, height >= MACROS_BELOW_HEIGHT)
}

/// The main area's width, pt: the window's less the sidebar while it's
/// out (0 before the window is measured).
fn main_width(sidebar: bool) -> f64 {
    let window = try_consume_context::<shell::WindowSize>().map_or(0.0, |size| size.0.read().0);
    if window <= 0.0 {
        return 0.0;
    }
    window - if sidebar { f64::from(shell::sidebar_w()) } else { 0.0 }
}

/// The window's height, pt (0 before the window is measured).
fn window_height() -> f64 {
    try_consume_context::<shell::WindowSize>().map_or(0.0, |size| size.0.read().1)
}

/// Under this window width (pt) the foot bar's buttons drop their labels.
pub const COMPACT_FOOT_BELOW: f64 = 1280.0;

/// Whether a window `width` wide has the foot bar's buttons as marks only
/// (a width not measured yet, 0, keeps the labels).
#[must_use]
pub fn compact_foot(width: f64) -> bool {
    width > 0.0 && width < COMPACT_FOOT_BELOW
}

/// The foot bar is compact (its buttons marks only): what [`shell::FootButton`] reads.
#[derive(Clone, Copy)]
pub(crate) struct CompactFoot(pub Signal<bool>);

/// Old Signal's foot bar (`features/rigs/guitar/src/ui/tablet/mod.rs`
/// `TabletFoot` in the legacy tree): the app's way out, then Perform ·
/// Build · Edit; Perform's middle (Chart · Routing · Browser ·
/// Arrangement) and Macros; the chart's own controls while it holds the
/// middle, else the FX row's preset bar while the FX row is up; the dock's
/// Switches · FX; Setup. Build, Edit and Setup have no views in this
/// Signal yet: their buttons say so.
#[component]
fn TabletFoot(
    way_out: Option<(&'static str, EventHandler<()>)>,
    /// The window is narrow (upright): the buttons are their marks.
    narrow: bool,
    /// Build is open (else Perform), and the press that changes it.
    building: bool,
    on_building: EventHandler<bool>,
    /// The Stage view, asked for.
    on_stage: EventHandler<()>,
    middle: MainView,
    has_chart: bool,
    on_middle: EventHandler<MainView>,
    chart_tools: Option<Element>,
    macros: bool,
    on_macros: EventHandler<()>,
    switches: bool,
    on_switches: EventHandler<()>,
    fx: bool,
    on_fx: EventHandler<()>,
) -> Element {
    let (chart, routing, browser, arrangement) = (
        middle == MainView::Chart && has_chart,
        middle == MainView::Routing || (middle == MainView::Chart && !has_chart),
        middle == MainView::Browser,
        middle == MainView::Arrangement,
    );
    // Narrower than every label needs: the buttons are their marks, their
    // names in their titles.
    let compact = narrow || try_use_context::<shell::WindowSize>().is_some_and(|size| compact_foot(size.0.read().0));
    use_context_provider(|| CompactFoot(Signal::new(compact)));
    let mut lent = use_context::<CompactFoot>().0;
    if *lent.peek() != compact {
        lent.set(compact);
    }
    rsx! {
        FootBar {
            // The app's way out (the rig chooser), a view's tab to the left
            // of Perform: a press leaves the stage.
            if let Some((label, on_out)) = way_out {
                FootButton { label, on: false, pin: false, mark: "way-out", onclick: move |_| on_out.call(()),
                    path { d: "M11 3.5 5.5 9l5.5 5.5", fill: "none", stroke: ink(false), stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
                }
                Rule {}
            }
            // Perform and Build, the views as tabs (Edit comes back when it
            // has a view of its own).
            FootButton { label: "Perform", on: !building, pin: false, mark: "perform", onclick: move |_| on_building.call(false),
                path { d: "M5 3.5v11l9-5.5Z", fill: ink(!building) }
            }
            FootButton { label: "Stage", on: false, pin: false, mark: "stage", onclick: move |_| on_stage.call(()),
                rect { x: "2", y: "3.5", width: "14", height: "8", rx: "1.5", fill: "none", stroke: ink(false), stroke_width: "1.4" }
                path { d: "M5 14.5h8", stroke: ink(false), stroke_width: "1.4", stroke_linecap: "round" }
            }
            FootButton { label: "Build", on: building, pin: false, mark: "build", onclick: move |_| on_building.call(true),
                rect { x: "2.5", y: "2.5", width: "5.5", height: "5.5", rx: "1.2", fill: "none", stroke: ink(building), stroke_width: "1.4" }
                rect { x: "10", y: "2.5", width: "5.5", height: "5.5", rx: "1.2", fill: "none", stroke: ink(building), stroke_width: "1.4" }
                rect { x: "2.5", y: "10", width: "5.5", height: "5.5", rx: "1.2", fill: "none", stroke: ink(building), stroke_width: "1.4" }
                path { d: "M12.75 10v5.5M10 12.75h5.5", stroke: ink(building), stroke_width: "1.4", stroke_linecap: "round" }
            }
            Rule {}
            // Perform's own: what the middle holds, the macros, the chart's
            // controls or the FX row's preset bar (Build has its own).
            if !building {
            // What the middle holds, and the macros along the top.
            Group {
                if has_chart {
                    FootButton { label: "Chart", on: chart, pin: true, grouped: true, mark: "chart", onclick: move |_| on_middle.call(MainView::Chart),
                        rect { x: "3.5", y: "2", width: "11", height: "14", rx: "1.5", fill: "none", stroke: ink(chart), stroke_width: "1.4" }
                        path { d: "M6 6h6M6 9h6M6 12h4", stroke: ink(chart), stroke_width: "1.4", stroke_linecap: "round" }
                    }
                }
                FootButton { label: "Routing", on: routing, pin: true, grouped: true, mark: "routing", onclick: move |_| on_middle.call(MainView::Routing),
                    circle { cx: "3.5", cy: "9", r: "1.8", fill: "none", stroke: ink(routing), stroke_width: "1.4" }
                    circle { cx: "14.5", cy: "4.5", r: "1.8", fill: "none", stroke: ink(routing), stroke_width: "1.4" }
                    circle { cx: "14.5", cy: "13.5", r: "1.8", fill: "none", stroke: ink(routing), stroke_width: "1.4" }
                    path { d: "M5.3 9H8m0 0c2 0 2-4.5 4.7-4.5M8 9c2 0 2 4.5 4.7 4.5", fill: "none", stroke: ink(routing), stroke_width: "1.4", stroke_linecap: "round" }
                }
                FootButton { label: "Browser", on: browser, pin: true, grouped: true, mark: "browser", onclick: move |_| on_middle.call(MainView::Browser),
                    path { d: "M3 3.5h3v11H3ZM7.5 3.5h3v11h-3ZM12 4l2.8-.8 2 10.6-2.8.8Z", fill: "none", stroke: ink(browser), stroke_width: "1.4", stroke_linejoin: "round" }
                }
                // The song's arrangement (new here: old Signal had none).
                FootButton { label: "Arrangement", on: arrangement, pin: true, grouped: true, mark: "arrangement", onclick: move |_| on_middle.call(MainView::Arrangement),
                    rect { x: "2", y: "3", width: "6", height: "4", rx: "1", fill: "none", stroke: ink(arrangement), stroke_width: "1.4" }
                    rect { x: "9", y: "3", width: "7", height: "4", rx: "1", fill: "none", stroke: ink(arrangement), stroke_width: "1.4" }
                    rect { x: "2", y: "11", width: "9", height: "4", rx: "1", fill: "none", stroke: ink(arrangement), stroke_width: "1.4" }
                }
            }
            FootButton { label: "Macros", on: macros, pin: true, mark: "macros", onclick: move |_| on_macros.call(()),
                circle { cx: "4.5", cy: "9", r: "2.6", fill: "none", stroke: ink(macros), stroke_width: "1.4" }
                circle { cx: "13.5", cy: "9", r: "2.6", fill: "none", stroke: ink(macros), stroke_width: "1.4" }
                path { d: "M4.5 9 6 7.4M13.5 9l1.5-1.6", stroke: ink(macros), stroke_width: "1.4", stroke_linecap: "round" }
                path { d: "M8 4.5h2M8 13.5h2", stroke: ink(macros), stroke_width: "1.4", stroke_linecap: "round" }
            }
            // The FX row's block and its preset, while the row is up; the
            // chart's own controls take that room while it holds the middle.
            if fx {
                preset_bar::FxPresetBar {}
            } else if let Some(tools) = chart_tools {
                Rule {}
                // Clipped, never over Switches: this bar holds Rigs and
                // Arrangement beyond old Signal's, so under ~1400 px the
                // controls' right end (▼, Fit) runs out of room.
                div { style: "flex: 1; min-width: 0; overflow: hidden; display: flex; align-items: center; justify-content: center;",
                    {tools}
                }
            } else {
                span { style: "flex: 1;" }
            }
            } else if fx {
                preset_bar::FxPresetBar {}
            } else {
                span { style: "flex: 1;" }
            }
            Group {
                FootButton { label: "Switches", on: switches, pin: true, grouped: true, mark: "switches",
                    onclick: move |_| on_switches.call(()),
                    rect { x: "2", y: "5", width: "4", height: "8", rx: "1", fill: "none", stroke: ink(switches), stroke_width: "1.4" }
                    rect { x: "7", y: "5", width: "4", height: "8", rx: "1", fill: "none", stroke: ink(switches), stroke_width: "1.4" }
                    rect { x: "12", y: "5", width: "4", height: "8", rx: "1", fill: "none", stroke: ink(switches), stroke_width: "1.4" }
                }
                FootButton { label: "FX", on: fx, pin: true, grouped: true, mark: "fx", onclick: move |_| on_fx.call(()),
                    circle { cx: "5", cy: "6", r: "2.2", fill: "none", stroke: ink(fx), stroke_width: "1.4" }
                    circle { cx: "13", cy: "12", r: "2.2", fill: "none", stroke: ink(fx), stroke_width: "1.4" }
                    path { d: "M2 6h0.8M7.2 6H16M2 12h8.8M15.2 12H16", stroke: ink(fx), stroke_width: "1.4", stroke_linecap: "round" }
                }
            }
        }
    }
}

#[cfg(test)]
mod chosen_tests {
    use std::rc::Rc;

    use super::FileAsked;

    #[test]
    fn a_file_chosen_is_one_its_block_plays() {
        let asked = |kind| FileAsked {
            missing: "/c/amp".to_owned(),
            kind,
            chosen: Rc::new(|_| {}),
        };
        assert_eq!(asked("nam").plays(br#"{"version":"0.5.4","architecture":"WaveNet"}"#), Ok(()));
        assert_eq!(asked("wav").plays(b"RIFF\x24\0\0\0WAVEfmt "), Ok(()));
        for (kind, other) in [("nam", &b"RIFF\x24\0\0\0WAVE"[..]), ("nam", b"{}"), ("wav", b"RIFF"), ("wav", b"")] {
            assert!(asked(kind).plays(other).is_err(), "{kind}: {other:?}");
        }
        let old = asked("nam").plays(br#"{"version":"0.5.4","architecture":"ConvNet"}"#);
        assert!(old.is_err_and(|why| why.contains("ConvNet")));
    }
}

#[cfg(test)]
mod fit_tests {
    use super::phone_fit;

    #[test]
    fn a_phone_starts_without_the_sidebar_and_a_short_window_without_the_macros() {
        assert_eq!(phone_fit(1194.0, 834.0, 360.0), (true, true), "an iPad held flat: both");
        assert_eq!(
            phone_fit(834.0, 1194.0, 360.0),
            (true, true),
            "an iPad upright: 474 pt left, the sidebar stays"
        );
        assert_eq!(
            phone_fit(844.0, 390.0, 360.0),
            (true, false),
            "a phone on its side: the sidebar fits, the macros don't"
        );
        assert_eq!(phone_fit(390.0, 844.0, 360.0), (false, true), "a phone upright");
    }
}
