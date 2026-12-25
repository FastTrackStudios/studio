//! The lights' link (`lan-carrier`, `ignition-link`), hosted for as long as
//! this Studio runs the lights: opened at launch (so macOS asks about
//! incoming connections then, never mid-show), served by one window's root
//! whatever it shows (Home, the Venue screenset, a session) and across song
//! changes, closed when that window goes (the app quits) or the setting is
//! turned off. One host per Studio: the first window to claim it serves it;
//! another takes over if that one closes.
//!
//! Hosting is the launch's to ask for ([`configure`]): the desktop app with
//! an engine of its own asks; a joined window, a headless Studio, the
//! harness and the gallery don't, so nothing they run opens a port. The
//! setting (on unless turned off) is kept as `lights-link.off` beside the
//! pass; `STUDIO_LIGHTS_LINK=0` turns it off for a launch.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use dioxus::prelude::*;

/// How a launch hosts the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSettings {
    /// Where the pass is kept (made the first time).
    pub pass_file: PathBuf,
    /// Where "off" is kept: the setting is off while this file is there.
    pub off_file: PathBuf,
    /// The port to listen on (0: any free one, for tests).
    pub port: u16,
    /// Off for this launch whatever the setting (`STUDIO_LIGHTS_LINK=0`).
    pub forced_off: bool,
}

impl LinkSettings {
    /// This machine's: the pass and the setting in `<data>/studio/`, the
    /// port `STUDIO_LIGHTS_PORT` else 47710, off with `STUDIO_LIGHTS_LINK=0`.
    /// None without a data folder.
    #[must_use]
    pub fn of_this_machine(data_dir: Option<PathBuf>, env: &dyn Fn(&str) -> Option<String>) -> Option<LinkSettings> {
        let folder = data_dir?.join("studio");
        Some(LinkSettings {
            pass_file: folder.join("lights-link.pass"),
            off_file: folder.join("lights-link.off"),
            port: env("STUDIO_LIGHTS_PORT")
                .and_then(|p| p.parse().ok())
                .unwrap_or(studio_assembly::LIGHTS_PORT),
            forced_off: env("STUDIO_LIGHTS_LINK").is_some_and(|on| on == "0"),
        })
    }

    /// Whether the link is wanted.
    #[must_use]
    pub fn on(&self) -> bool {
        !self.forced_off && !self.off_file.exists()
    }
}

/// The process's one host: how it was asked for, the link while it's open,
/// the window serving it, and when opening last failed.
#[derive(Default)]
struct Slot {
    settings: Option<LinkSettings>,
    link: Option<Arc<studio_assembly::LightsLink>>,
    owner: Option<u64>,
    failed_at: Option<std::time::Instant>,
    why: Option<String>,
}

// layout:allow(static) one host per process: every window's root asks the same slot, and the link outlives any one window
static SLOT: Mutex<Slot> = Mutex::new(Slot {
    settings: None,
    link: None,
    owner: None,
    failed_at: None,
    why: None,
});

fn slot() -> MutexGuard<'static, Slot> {
    SLOT.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How long after a failed open (the port taken) the next try waits.
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(5);

impl Slot {
    /// The link open, if it's wanted and can be: opened now if not yet.
    fn open(&mut self) -> Option<Arc<studio_assembly::LightsLink>> {
        let settings = self.settings.clone()?;
        if !settings.on() {
            self.close();
            return None;
        }
        if self.link.is_none() && self.failed_at.is_none_or(|at| at.elapsed() >= RETRY_AFTER) {
            match studio_assembly::lights_link(&settings.pass_file, settings.port, ignition_link::DESK) {
                Ok(link) => {
                    tracing::info!(port = link.port, "studio: the lights' link is open to the local network");
                    (self.failed_at, self.why) = (None, None);
                    self.link = Some(Arc::new(link));
                }
                Err(why) => {
                    if self.why.is_none() {
                        tracing::warn!(port = settings.port, error = %why, "studio: the lights' link didn't open; no phone can drive Ignition");
                    }
                    (self.failed_at, self.why) = (Some(std::time::Instant::now()), Some(why.to_string()));
                }
            }
        }
        self.link.clone()
    }

    /// The relay stopped (its phones dropped), no one serving it.
    fn close(&mut self) {
        if self.link.take().is_some() {
            tracing::info!("studio: the lights' link is closed");
        }
        self.owner = None;
    }
}

/// Host the link as `settings` say, from now: opened at once when on (at
/// launch: macOS asks about incoming connections now, not when a phone
/// first knocks). Called by the app before its windows open.
pub fn configure(settings: LinkSettings) {
    let mut slot = slot();
    slot.settings = Some(settings);
    let _ = slot.open();
}

/// Host nothing more: the link closed, the settings forgotten.
pub fn unconfigure() {
    let mut slot = slot();
    slot.close();
    slot.settings = None;
}

/// Whether hosting was asked for (the chip and the setting show only then).
#[must_use]
pub fn configured() -> bool {
    slot().settings.is_some()
}

/// Whether the setting is on (and hosting was asked for).
#[must_use]
pub fn is_on() -> bool {
    slot().settings.as_ref().is_some_and(LinkSettings::on)
}

/// The setting turned on or off, kept for the next launch: off closes the
/// link now; on opens it at the next window's turn.
///
/// # Errors
/// The setting couldn't be written.
pub fn set_on(on: bool) -> std::io::Result<()> {
    let mut slot = slot();
    let Some(settings) = slot.settings.clone() else { return Ok(()) };
    if on {
        match std::fs::remove_file(&settings.off_file) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => return Err(why),
            _ => {}
        }
        slot.failed_at = None;
    } else {
        if let Some(folder) = settings.off_file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(
            &settings.off_file,
            "The phone's lights link is off. Delete this file (or turn it on in Studio) to host it again.\n",
        )?;
        slot.close();
    }
    Ok(())
}

/// The link's port and pass while it's open.
#[must_use]
pub fn hosted() -> Option<(u16, String)> {
    slot().link.as_ref().map(|link| (link.port, link.pass.clone()))
}

/// Why the link isn't open when it should be (the port taken).
#[must_use]
pub fn trouble() -> Option<String> {
    let slot = slot();
    slot.link.is_none().then(|| slot.why.clone()).flatten()
}

/// The link for window `window` to serve: its own while it serves it, none
/// while another window does or it's off.
fn claim(window: u64) -> Option<Arc<studio_assembly::LightsLink>> {
    let mut slot = slot();
    if slot.owner.is_some_and(|owner| owner != window) {
        return None;
    }
    let link = slot.open()?;
    slot.owner = Some(window);
    Some(link)
}

/// Window `window` serves no more (it closed): the link closed with it,
/// another window opening it again at its turn.
fn release(window: u64) {
    let mut slot = slot();
    if slot.owner == Some(window) {
        slot.close();
    }
}

/// A window's serving of the link, given back when its root goes.
struct Serving(u64);

impl Drop for Serving {
    fn drop(&mut self) {
        release(self.0);
    }
}

/// How a window's chip reads the link: (words, colour).
pub type Chip = Option<(String, String)>;

/// The chip's words for the link open with `phones` on.
#[must_use]
pub fn chip_words(pass: &str, phones: usize) -> (String, String) {
    (
        match phones {
            0 => format!("Phone pass {pass}"),
            1 => format!("{pass} · 1 phone"),
            n => format!("{pass} · {n} phones"),
        },
        if phones > 0 { "green" } else { "grey" }.to_owned(),
    )
}

/// The chip while this window doesn't serve the link: off, failing, or
/// served by another window (none).
fn idle_chip() -> Chip {
    if !configured() {
        return None;
    }
    if !is_on() {
        return Some(("Phone link off".to_owned(), "grey".to_owned()));
    }
    trouble().map(|_| ("Phone link down".to_owned(), "red".to_owned()))
}

/// The lights' link served from a window's root while this window holds it
/// (`ignition-link`): what a phone presses pressed on `busk`, the window's
/// one busk, the Console's too, and driven as the Console's presses are;
/// what it asks done as the pages' asks are; the busk and the desk sent
/// back. `chip` says the pass and how many phones are on. The lights never
/// wait on a phone: one that drops is only gone from the count.
pub fn use_host(screen: crate::screen::Screen, busk: Signal<launcher_model::busk::Busk>, live: Signal<playback::Live>, chip: Signal<Chip>) {
    use crate::lights_busk::{ask, fill, refresh_live};
    use launcher_model::live_fx::LightAsk;
    // layout:allow(static) each window's root a number of its own, for which one serves the link
    static WINDOWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let window = use_hook(|| WINDOWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    use_future(move || {
        let screen = screen.clone();
        let mut busk = busk;
        let mut chip = chip;
        async move {
            if screen.platform.hub.is_none() {
                return;
            }
            let _serving = Serving(window);
            let mut host: Option<(Arc<studio_assembly::LightsLink>, ignition_link::DeskHost)> = None;
            let mut desk_sent = f64::NEG_INFINITY;
            // A host that goes takes nobody's release with it.
            let lifted = busk;
            let lift = |host: &mut Option<(Arc<studio_assembly::LightsLink>, ignition_link::DeskHost)>| {
                let Some((_, mut gone)) = host.take() else { return };
                let mut busk = lifted;
                for heard in gone.lift_all(launcher_view::now_ms()) {
                    if let ignition_link::Heard::Press { press, .. } = heard {
                        let drives = busk.write().press(press);
                        ask(&screen, busk, None, LightAsk::Drives(drives));
                    }
                }
            };
            loop {
                // Asked again each turn: turned off, it's gone at once.
                let served = claim(window);
                let shown = match served {
                    None => {
                        lift(&mut host);
                        futures_timer::Delay::new(std::time::Duration::from_millis(250)).await;
                        idle_chip()
                    }
                    Some(link) => {
                        futures_timer::Delay::new(std::time::Duration::from_millis(20)).await;
                        if host.as_ref().is_none_or(|(had, _)| !Arc::ptr_eq(had, &link)) {
                            lift(&mut host);
                            host = Some((link.clone(), ignition_link::DeskHost::new(link.carrier.clone())));
                            desk_sent = f64::NEG_INFINITY;
                        }
                        let Some((_, desk_host)) = host.as_mut() else { continue };
                        let now = launcher_view::now_ms();
                        let mut pressed = false;
                        for heard in desk_host.poll(now) {
                            pressed = true;
                            match heard {
                                ignition_link::Heard::Press { press, .. } => {
                                    let drives = busk.write().press(press);
                                    if !drives.is_empty() {
                                        ask(&screen, busk, None, LightAsk::Drives(drives));
                                    }
                                }
                                ignition_link::Heard::Ask { ask: asked, .. } => {
                                    ask(&screen, busk, None, asked);
                                    // What it changed is on the phone soon, not at the next full second.
                                    desk_sent = desk_sent.min(now - 900.0);
                                }
                            }
                        }
                        if pressed {
                            refresh_live(&screen, live);
                        }
                        desk_host.publish_busk(&busk.peek(), now);
                        if desk_host.controllers() > 0 && (desk_host.wants_desk() || now - desk_sent >= 1_000.0) {
                            let mut desk = crate::launcher::phone_desk(&screen);
                            fill(&screen, &mut desk);
                            desk_host.publish_desk(&desk);
                            desk_sent = now;
                        }
                        Some(chip_words(&link.pass, desk_host.controllers()))
                    }
                };
                if *chip.peek() != shown {
                    chip.set(shown);
                }
            }
        }
    });
}

// ── on screen ────────────────────────────────────────────────────────────

/// How wide the chip is in the bar.
pub const CHIP_WIDTH: f64 = 44.0;

fn dot_colour(colour: &str) -> &'static str {
    match colour {
        "green" => "#22c55e",
        "red" => "#ef4444",
        "amber" => "#f59e0b",
        _ => "#6b7280",
    }
}

/// The chip in the window's bar, beside the mode selector: an icon, as
/// Signal's status icons, in the link's colour (grey: no phone on, green:
/// phones on, red: down), the pass and the phones in its title. Pressing it
/// opens the menu ([`Menu`]). Nothing where this Studio doesn't host the link.
#[component]
pub fn ChipFace(chip: ReadSignal<Chip>, open: Signal<bool>) -> Element {
    let Some((words, colour)) = chip() else { return rsx! {} };
    let mut open = open;
    let bg = if open() { "#26292f" } else { "transparent" };
    let ink = dot_colour(&colour);
    rsx! {
        div {
            "data-lights-link": "{words}",
            title: "Lights link · {words}",
            style: "flex:none; width:{CHIP_WIDTH}px; height:100%; display:flex; align-items:center; justify-content:center; \
                    background:{bg}; cursor:pointer;",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| open.toggle(),
            // A phone with waves beside it: phones driving the lights.
            svg { key: "{ink}", width: "17", height: "17", view_box: "0 0 16 16",
                rect { x: "2.5", y: "2", width: "7", height: "12", rx: "1.5", fill: "none", stroke: ink, stroke_width: "1.4" }
                path { d: "M11.5 5.5a3.5 3.5 0 0 1 0 5M13.5 3.5a6.3 6.3 0 0 1 0 9", fill: "none", stroke: ink, stroke_width: "1.4", stroke_linecap: "round" }
            }
        }
    }
}

/// The chip's menu, at the window's top right: the pass, the port, the
/// phones, and the setting (on unless turned off, kept for next time).
#[component]
pub fn Menu(chip: ReadSignal<Chip>, open: Signal<bool>) -> Element {
    let mut open = open;
    if !open() {
        return rsx! {};
    }
    let words = chip().map(|(words, _)| words).unwrap_or_default();
    let on = is_on();
    let hosted = hosted();
    let rows: Vec<(&str, String)> = match &hosted {
        Some((port, pass)) => vec![("Pass", pass.clone()), ("Port", port.to_string()), ("Now", words)],
        None if on => vec![("Now", trouble().unwrap_or_else(|| "opening".to_owned()))],
        None => vec![("Now", "off: no phone can drive the lights".to_owned())],
    };
    let toggle = if on { "Turn the phone link off" } else { "Turn the phone link on" };
    rsx! {
        div { style: "position:absolute; inset:0; z-index:40;", onclick: move |_| open.set(false) }
        div {
            style: "position:absolute; top:4px; right:8px; z-index:41; width:300px; padding:6px; background:#17181b; border:1px solid #2a2c31; \
                    border-radius:12px; display:flex; flex-direction:column; gap:2px; box-shadow:0 10px 30px rgba(0,0,0,0.5);",
            div {
                style: "display:flex; flex-direction:column; gap:3px; padding:8px 10px 10px 10px; border-bottom:1px solid #2a2c31; margin-bottom:4px;",
                for (label, value) in rows {
                    div {
                        style: "display:flex; gap:10px; font-size:11px; line-height:15px;",
                        span { style: "flex:none; width:82px; color:#8b9099; font-weight:600;", "{label}" }
                        span { style: "flex:1 1 0; min-width:0; color:#e5e7eb;", "{value}" }
                    }
                }
            }
            button {
                "data-lights-link-toggle": if on { "off" } else { "on" },
                style: "text-align:left; padding:8px 10px; border:none; border-radius:8px; background:transparent; color:#e5e7eb; font-size:12px; font-weight:600; cursor:pointer;",
                onclick: move |event| {
                    event.stop_propagation();
                    if let Err(why) = set_on(!on) {
                        tracing::warn!(error = %why, "studio: the lights link's setting wasn't kept");
                    }
                    open.set(false);
                },
                "{toggle}"
            }
        }
    }
}
