//! The phone driving the lights machine's Ignition (`ignition-link` over
//! `studio_ios_assembly::lights_link`, `docs/devices-and-modes.md`): the
//! Console's presses go there, and its busk and desk come back to be shown.
//! The phone runs no busk of its own while linked; its 3D stage still plays
//! the sACN the lights machine sends it.
//!
//! - Where and how: the machine (`voyager.local`, or `host:port`) and the
//!   pass shown on its Console, entered once on the connect sheet
//!   ([`ConnectSheet`]) and remembered in the app's folder
//!   (`.lights-link`, never shown by the Files app), or given by
//!   `STUDIO_LIGHTS` and `STUDIO_LIGHTS_PASS` on a desktop run.
//! - The link stays up across tabs (it lives with the window), rejoins by
//!   itself when the network drops, and says how it stands on the
//!   Console's chip ("Lights · voyager ● 12 ms").

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dioxus::prelude::*;
use ignition_link::{DeskLink, Status};
use launcher_model::busk::{Busk, BuskPress};
use launcher_model::desk::PhoneDesk;
use launcher_model::live_fx::LightAsk;

/// The machine a phone looks for first.
pub const DEFAULT_MACHINE: &str = "voyager.local";

/// Where the lights machine is and its pass, and this phone's id on its
/// link (kept, so a phone back after a drop takes its own place).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub machine: String,
    pub pass: String,
    pub me: u64,
}

impl Settings {
    fn file(root: &Path) -> PathBuf {
        root.join(".lights-link")
    }

    /// The kept settings in `root` (the app's folder), else the desktop
    /// run's environment.
    pub fn read(root: &Path) -> Option<Settings> {
        let kept = std::fs::read_to_string(Settings::file(root)).ok().and_then(|text| {
            let mut lines = text.lines().map(str::trim);
            let (machine, pass, me) = (lines.next()?, lines.next()?, lines.next().and_then(|id| id.parse().ok()).unwrap_or_else(fresh_id));
            Some(Settings { machine: machine.to_owned(), pass: pass.to_owned(), me })
        });
        kept.or_else(|| {
            let machine = std::env::var("STUDIO_LIGHTS").ok()?;
            Some(Settings { machine, pass: std::env::var("STUDIO_LIGHTS_PASS").ok()?, me: fresh_id() })
        })
    }

    /// Kept in `root`.
    pub fn keep(&self, root: &Path) {
        let text = format!("{}\n{}\n{}\n", self.machine, self.pass, self.me);
        if let Err(why) = std::fs::write(Settings::file(root), text) {
            tracing::warn!(error = %why, "studio-ios: the lights link's settings weren't kept");
        }
    }
}

/// An id for this phone on the link, never the lights machine's own (1).
fn fresh_id() -> u64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.as_nanos());
    (u64::try_from(nanos % u128::from(u64::MAX)).unwrap_or(7).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 2) & !1
}

/// This device's own clock, ms (not the busk's: `launcher_view::now_ms`
/// is the lights machine's once the offset is set).
fn here_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// The link, while there is one.
struct Open {
    settings: Settings,
    link: studio_ios_assembly::LightsLink,
    desk: DeskLink,
}

/// The phone's link to the lights machine, shared by the window's pages.
#[derive(Clone)]
pub struct LightsLink {
    root: PathBuf,
    open: Rc<RefCell<Option<Open>>>,
    /// The busk and desk as the lights machine last sent them.
    pub busk: Signal<Busk>,
    pub desk: Signal<Option<PhoneDesk>>,
    /// The chip: words and dot.
    pub chip: Signal<Option<(String, String)>>,
    /// The connect sheet is up.
    pub sheet: Signal<bool>,
    /// When this phone last pressed (its clock, ms), and whether the
    /// lights machine has sent a busk since that wasn't shown: what it
    /// sends back while a finger moves is a press or two behind.
    pressed_at: Rc<std::cell::Cell<f64>>,
    behind: Rc<std::cell::Cell<bool>>,
}

/// How long after this phone's last press what the lights machine sends
/// back waits to be shown: a fader dragged shows the finger, not the echo
/// of where it was a round trip ago.
const HOLD_ECHO_MS: f64 = 250.0;

impl LightsLink {
    /// Whether settings are there (the Ignition tab shows the Console, else
    /// the connect sheet).
    pub fn configured(&self) -> bool {
        self.open.borrow().is_some()
    }

    /// The settings in use, for the sheet to start from.
    pub fn settings(&self) -> Option<Settings> {
        self.open.borrow().as_ref().map(|open| open.settings.clone())
    }

    /// Link to `machine` with `pass`, kept for next time.
    ///
    /// # Errors
    /// The pass isn't one (the words).
    pub fn connect(&self, machine: &str, pass: &str) -> Result<(), String> {
        let me = self.settings().map_or_else(fresh_id, |s| s.me);
        let settings = Settings { machine: machine.trim().to_owned(), pass: pass.trim().to_owned(), me };
        let opened = open(&settings)?;
        settings.keep(&self.root);
        *self.open.borrow_mut() = Some(opened);
        Ok(())
    }

    /// A press, to the lights machine (refused while it's away: said on
    /// the chip, never queued).
    ///
    /// Shown at once: the press is applied to the busk shown here too (as
    /// the lights machine will apply it), so a fader follows the finger in
    /// the frame it moves instead of a round trip and a poll later.
    pub fn press(&self, press: BuskPress) {
        let Some(open) = self.open.borrow().as_ref().map(|open| open.desk.press(press.clone())) else { return };
        if let Err(why) = open {
            tracing::debug!(error = %why, "studio-ios: a press didn't reach the lights");
            return;
        }
        self.pressed_at.set(here_ms());
        let mut busk = self.busk;
        // What it drives is the lights machine's to send; this is the picture.
        drop(busk.write().press(press));
    }

    /// An ask, to the lights machine.
    pub fn ask(&self, ask: LightAsk) {
        if let Some(open) = self.open.borrow().as_ref() {
            let _ = open.desk.ask(ask);
        }
    }

    /// Dial again now (the app came back to the front, the chip pressed).
    pub fn retry(&self) {
        if let Some(open) = self.open.borrow().as_ref() {
            open.link.retry();
        }
    }
}

fn open(settings: &Settings) -> Result<Open, String> {
    let link = studio_ios_assembly::lights_link(&settings.machine, settings.me, &settings.pass)?;
    let desk = DeskLink::new(link.carrier());
    Ok(Open { settings: settings.clone(), link, desk })
}

/// The machine's name as the chip says it: `voyager` of `voyager.local:47710`.
pub fn machine_name(machine: &str) -> String {
    let host = machine.rsplit_once(':').filter(|(_, port)| port.parse::<u16>().is_ok()).map_or(machine, |(host, _)| host);
    host.trim_end_matches(".local").to_owned()
}

/// The link for the window: opened from `root`'s settings, polled every
/// 40 ms (what arrived shown, the busk's clock set to the lights
/// machine's), its chip kept. Given to the pages as a context.
pub fn use_lights_link(root: PathBuf) -> LightsLink {
    let busk = use_signal(Busk::default);
    let desk = use_signal(|| None::<PhoneDesk>);
    let chip = use_signal(|| None::<(String, String)>);
    let sheet = use_signal(|| false);
    let link = use_hook(|| {
        let opened = Settings::read(&root).and_then(|settings| open(&settings).inspect_err(|why| tracing::warn!(error = %why, "studio-ios: the kept lights link didn't open")).ok());
        LightsLink { root: root.clone(), open: Rc::new(RefCell::new(opened)), busk, desk, chip, sheet, pressed_at: Rc::default(), behind: Rc::default() }
    });
    use_context_provider(|| link.clone());
    let polled = link.clone();
    use_future(move || {
        let link = polled.clone();
        let (mut busk, mut desk, mut chip) = (link.busk, link.desk, link.chip);
        async move {
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(40)).await;
                let mut open = link.open.borrow_mut();
                let Some(open) = open.as_mut() else {
                    if chip.peek().is_some() {
                        chip.set(None);
                    }
                    continue;
                };
                let now = here_ms();
                let changed = open.desk.poll(now);
                link.behind.set(link.behind.get() || changed.busk);
                // Pressed just now: what comes back waits (`HOLD_ECHO_MS`).
                if link.behind.get()
                    && now - link.pressed_at.get() >= HOLD_ECHO_MS
                    && let Some(sent) = open.desk.busk()
                {
                    link.behind.set(false);
                    if *busk.peek() != *sent {
                        busk.set(sent.clone());
                    }
                }
                if changed.desk {
                    desk.set(open.desk.desk().cloned());
                }
                launcher_view::set_clock_offset(open.desk.offset());
                let name = machine_name(&open.settings.machine);
                let shown = if open.link.refused() {
                    (format!("Lights · {name} ● wrong pass"), "red".to_owned())
                } else {
                    let status = open.desk.status(now);
                    let (words, dot) = ignition_link::chip(status, &name);
                    let words = match (status, open.link.trouble()) {
                        (Status::Waiting | Status::Lost { .. }, Some(why)) if why != "connecting" => format!("{words} · {why}"),
                        _ => words,
                    };
                    (words, dot.name().to_owned())
                };
                if chip.peek().as_ref() != Some(&shown) {
                    chip.set(Some(shown));
                }
            }
        }
    });
    link
}

/// The Console's contexts on a phone: the busk shown is the lights
/// machine's, every press goes there, the chip says the link and opens the
/// connect sheet.
pub fn use_remote_console(link: &LightsLink) {
    use_context_provider(|| launcher_view::BuskShared(link.busk));
    let pressing = link.clone();
    let remote = use_callback(move |press: BuskPress| pressing.press(press));
    use_context_provider(|| launcher_view::RemoteBusk(remote));
    let mut sheet = link.sheet;
    let retrying = link.clone();
    let open_sheet = use_callback(move |()| {
        retrying.retry();
        sheet.set(true);
    });
    use_context_provider(|| launcher_view::LinkChip(link.chip, Some(open_sheet)));
}

/// The keys of the sheet's keypad: a pass's (Crockford's base 32) or a
/// machine's name.
const PASS_KEYS: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const NAME_KEYS: &str = "abcdefghijklmnopqrstuvwxyz0123456789.-:";

/// What's typed, as the pass field shows it: dashes every four.
pub fn pass_shown(typed: &str) -> String {
    let mut out = String::new();
    for (n, c) in typed.chars().enumerate() {
        if n > 0 && n % 4 == 0 {
            out.push('-');
        }
        out.push(c);
    }
    out
}

/// The connect sheet: the machine and the pass, typed on keys of its own
/// (no system keyboard needed), Connect.
#[component]
pub fn ConnectSheet() -> Element {
    let link: LightsLink = use_context();
    let start = link.settings();
    let mut machine = use_signal(|| start.as_ref().map_or_else(|| DEFAULT_MACHINE.to_owned(), |s| s.machine.clone()));
    let mut pass = use_signal(|| start.as_ref().map(|s| s.pass.replace('-', "")).unwrap_or_default());
    let mut editing_machine = use_signal(|| false);
    let mut said = use_signal(|| None::<String>);
    let mut sheet = link.sheet;
    let connecting = link.clone();
    let connect = move |_| {
        if let Err(why) = studio_ios_assembly::check_pass(&pass.peek()) {
            said.set(Some(why));
            return;
        }
        match connecting.connect(&machine.peek(), &pass.peek()) {
            Ok(()) => {
                said.set(None);
                sheet.set(false);
            }
            Err(why) => said.set(Some(why)),
        }
    };
    let keys: Vec<char> = if editing_machine() { NAME_KEYS.chars().collect() } else { PASS_KEYS.chars().collect() };
    let field = "display:flex; justify-content:space-between; align-items:center; padding:10px 12px; border:1px solid #2c2f36; border-radius:8px; font:15px 'JetBrains Mono', monospace; color:#e8eaee; background:#121318;";
    let on = "border-color:#f0a63c;";
    rsx! {
        div { "data-link-sheet": "", style: "position:absolute; inset:0; z-index:30; background:rgba(4,4,6,.92); display:flex; flex-direction:column; gap:12px; padding:20px 16px; box-sizing:border-box; font:14px system-ui, sans-serif; color:#cfd3da;",
            div { style: "display:flex; justify-content:space-between; align-items:center;",
                span { style: "font-weight:700; font-size:16px; color:#f2f3f5;", "Connect to the lights" }
                if link.configured() {
                    button { "data-link-press": "close", style: "background:none; border:none; color:#9aa0aa; font-size:14px;", onclick: move |_| sheet.set(false), "Close" }
                }
            }
            span { style: "font-size:12px; color:#8a909a;", "The pass is on the lights machine's Console, beside the venue." }
            button { "data-link-field": "machine", style: if editing_machine() { format!("{field}{on}") } else { field.to_owned() }, onclick: move |_| editing_machine.set(true),
                span { style: "color:#8a909a; font:12px system-ui;", "Machine" }
                span { "{machine}" }
            }
            button { "data-link-field": "pass", style: if editing_machine() { field.to_owned() } else { format!("{field}{on}") }, onclick: move |_| editing_machine.set(false),
                span { style: "color:#8a909a; font:12px system-ui;", "Pass" }
                span { "data-link-pass": "{pass}", {if pass().is_empty() { "____-____-____".to_owned() } else { pass_shown(&pass()) }} }
            }
            if let Some(words) = said() {
                span { "data-link-said": "", style: "color:#ff7a6b; font-size:13px;", "{words}" }
            }
            div { style: "display:grid; grid-template-columns:repeat(8, 1fr); gap:6px;",
                for key in keys {
                    button { key: "{key}", "data-link-key": "{key}", style: "height:40px; border-radius:6px; border:1px solid #2a2d33; background:#1a1c21; color:#e8eaee; font:600 15px 'JetBrains Mono', monospace;",
                        onclick: move |_| {
                            if editing_machine() {
                                machine.write().push(key);
                            } else if pass.peek().len() < 12 {
                                pass.write().push(key);
                            }
                        },
                        "{key}"
                    }
                }
            }
            div { style: "display:grid; grid-template-columns:1fr 1fr 2fr; gap:8px;",
                button { "data-link-key": "back", style: "height:44px; border-radius:8px; border:1px solid #2a2d33; background:#1a1c21; color:#e8eaee;",
                    onclick: move |_| {
                        if editing_machine() { machine.write().pop(); } else { pass.write().pop(); }
                    },
                    "⌫"
                }
                button { "data-link-key": "clear", style: "height:44px; border-radius:8px; border:1px solid #2a2d33; background:#1a1c21; color:#e8eaee;",
                    onclick: move |_| {
                        if editing_machine() { machine.set(String::new()); } else { pass.set(String::new()); }
                    },
                    "Clear"
                }
                button { "data-link-press": "connect", style: "height:44px; border-radius:8px; border:none; background:#f0a63c; color:#121212; font-weight:800; letter-spacing:.06em;", onclick: connect, "CONNECT" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_kept_and_read_back_with_the_phones_id() {
        let root = tempfile::tempdir().expect("a folder");
        let kept = Settings { machine: "voyager.local".into(), pass: "K7QM-2XRD-9HTA".into(), me: 1234 };
        kept.keep(root.path());
        assert_eq!(Settings::read(root.path()), Some(kept));
    }

    #[test]
    fn the_chip_names_the_machine_and_a_typed_pass_reads_in_fours() {
        assert_eq!(machine_name("voyager.local"), "voyager");
        assert_eq!(machine_name("voyager.local:47710"), "voyager");
        assert_eq!(machine_name("192.168.1.20"), "192.168.1.20");
        assert_eq!(pass_shown("K7QM2XRD9H"), "K7QM-2XRD-9H");
    }

    #[test]
    fn a_phone_is_never_the_lights_machine() {
        assert!((0..100).map(|_| fresh_id()).all(|id| id != ignition_link::DESK.0 && id != 0));
    }
}
