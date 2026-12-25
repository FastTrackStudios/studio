//! The phone driving another machine's Ignition, when asked (`ignition-link`
//! over `studio_assembly::dial_lights`, `docs/devices-and-modes.md`):
//! the Console's presses go there, and its busk and desk come back to be
//! shown. **Optional**: the app runs Ignition on the phone by itself
//! (`ignition`), and links only once someone taps the Console's chip
//! ("On this phone") and connects. Its 3D stage then plays the sACN the
//! lights machine sends it.
//!
//! - Where and how: the machine (`voyager.local`, or `host:port`) and the
//!   pass shown on its Console, entered on the connect sheet
//!   ([`ConnectSheet`]) and remembered in the app's folder
//!   (`.lights-link`, never shown by the Files app) to fill the sheet the
//!   next time, or given by `STUDIO_LIGHTS` and `STUDIO_LIGHTS_PASS` on a
//!   desktop run. Remembered is not connected: the app always opens on
//!   the phone, and the sheet never opens by itself.
//! - Once connected the link stays up across tabs (it lives with the
//!   window), rejoins by itself when the network drops, and says how it
//!   stands on the Console's chip ("Lights · voyager ● 12 ms");
//!   Disconnect on the sheet goes back to the phone.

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
            let (machine, pass, me) = (
                lines.next()?,
                lines.next()?,
                lines.next().and_then(|id| id.parse().ok()).unwrap_or_else(fresh_id),
            );
            Some(Settings {
                machine: machine.to_owned(),
                pass: pass.to_owned(),
                me,
            })
        });
        kept.or_else(|| {
            let machine = std::env::var("STUDIO_LIGHTS").ok()?;
            Some(Settings {
                machine,
                pass: std::env::var("STUDIO_LIGHTS_PASS").ok()?,
                me: fresh_id(),
            })
        })
    }

    /// Kept in `root`.
    pub fn keep(&self, root: &Path) {
        let text = format!("{}\n{}\n{}\n", self.machine, self.pass, self.me);
        if let Err(why) = std::fs::write(Settings::file(root), text) {
            tracing::warn!(error = %why, "phone: the lights link's settings weren't kept");
        }
    }
}

/// An id for this phone on the link, never the lights machine's own (1).
fn fresh_id() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(7, |d| d.as_nanos());
    (u64::try_from(nanos % u128::from(u64::MAX))
        .unwrap_or(7)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        | 2)
        & !1
}

/// This device's own clock, ms (not the busk's: `launcher_view::now_ms`
/// is the lights machine's once the offset is set).
fn here_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// The link, while there is one.
struct Open {
    settings: Settings,
    link: studio_assembly::LightsDial,
    desk: DeskLink,
}

/// What the Console's chip says while the phone runs Ignition itself.
pub const ON_THIS_PHONE: &str = "On this phone";

/// The phone's link to the lights machine, shared by the window's pages.
#[derive(Clone)]
pub struct LightsLink {
    root: PathBuf,
    open: Rc<RefCell<Option<Open>>>,
    /// The settings remembered from last time (the sheet starts from them).
    kept: Rc<RefCell<Option<Settings>>>,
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
    /// Linked to a lights machine (what the pages drive), as a render reads it.
    pub linked: Signal<bool>,
}

/// How long after this phone's last press what the lights machine sends
/// back waits to be shown: a fader dragged shows the finger, not the echo
/// of where it was a round trip ago.
const HOLD_ECHO_MS: f64 = 250.0;

/// [`HOLD_ECHO_MS`] on a link this quick: on a slow one, long enough for the
/// press to get there and back. Shown sooner, a busk sent before the press got
/// there says the pad under the finger isn't down, and letting go of it would
/// never be sent.
fn echo_waits(status: Status) -> f64 {
    match status {
        Status::Up { rtt_ms } => HOLD_ECHO_MS.max(rtt_ms * 2.0),
        // Nothing heard for a while: what comes first was sent before.
        Status::Late { quiet_ms } | Status::Lost { quiet_ms } => HOLD_ECHO_MS.max(quiet_ms * 2.0),
        Status::Waiting => HOLD_ECHO_MS,
    }
}

impl LightsLink {
    /// Whether the phone is linked to a lights machine (else Ignition runs
    /// on the phone).
    pub fn connected(&self) -> bool {
        self.open.borrow().is_some()
    }

    /// The settings in use, else the remembered ones, for the sheet to
    /// start from.
    pub fn settings(&self) -> Option<Settings> {
        self.open
            .borrow()
            .as_ref()
            .map(|open| open.settings.clone())
            .or_else(|| self.kept.borrow().clone())
    }

    /// Back to the phone: the link closed (its settings still remembered).
    pub fn disconnect(&self) {
        let closed = self.open.borrow_mut().take();
        if let Some(open) = closed {
            *self.kept.borrow_mut() = Some(open.settings);
        }
        launcher_view::set_clock_offset(0.0);
        let mut linked = self.linked;
        linked.set(false);
    }

    /// Link to `machine` with `pass`, kept for next time.
    ///
    /// # Errors
    /// The pass isn't one (the words).
    pub fn connect(&self, machine: &str, pass: &str) -> Result<(), String> {
        let me = self.settings().map_or_else(fresh_id, |s| s.me);
        let settings = Settings {
            machine: machine.trim().to_owned(),
            pass: pass.trim().to_owned(),
            me,
        };
        let opened = open(&settings)?;
        settings.keep(&self.root);
        *self.kept.borrow_mut() = Some(settings);
        *self.open.borrow_mut() = Some(opened);
        let mut linked = self.linked;
        linked.set(true);
        Ok(())
    }

    /// A press, to the lights machine (refused while it's away: said on
    /// the chip, never queued).
    ///
    /// Shown at once: the press is applied to the busk shown here too (as
    /// the lights machine will apply it), so a fader follows the finger in
    /// the frame it moves instead of a round trip and a poll later.
    pub fn press(&self, press: BuskPress) {
        let Some(open) = self.open.borrow().as_ref().map(|open| open.desk.press(press.clone())) else {
            return;
        };
        if let Err(why) = open {
            tracing::debug!(error = %why, "phone: a press didn't reach the lights");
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
    let link = studio_assembly::dial_lights(&settings.machine, settings.me, &settings.pass)?;
    let desk = DeskLink::new(link.carrier());
    Ok(Open {
        settings: settings.clone(),
        link,
        desk,
    })
}

/// The machine's name as the chip says it: `voyager` of `voyager.local:47710`.
pub fn machine_name(machine: &str) -> String {
    let host = machine
        .rsplit_once(':')
        .filter(|(_, port)| port.parse::<u16>().is_ok())
        .map_or(machine, |(host, _)| host);
    host.trim_end_matches(".local").to_owned()
}

/// A link not connected, `root`'s remembered settings kept for the sheet.
fn closed(
    root: PathBuf,
    busk: Signal<Busk>,
    desk: Signal<Option<PhoneDesk>>,
    chip: Signal<Option<(String, String)>>,
    sheet: Signal<bool>,
    linked: Signal<bool>,
) -> LightsLink {
    let kept = Settings::read(&root);
    LightsLink {
        root,
        open: Rc::new(RefCell::new(None)),
        kept: Rc::new(RefCell::new(kept)),
        busk,
        desk,
        chip,
        sheet,
        linked,
        pressed_at: Rc::default(),
        behind: Rc::default(),
    }
}

/// The link for the window: closed (Ignition runs on the phone) with
/// `root`'s remembered settings ready for the sheet; once connected,
/// polled every 40 ms (what arrived shown, the busk's clock set to the
/// lights machine's), its chip kept. Given to the pages as a context.
pub fn use_lights_link(root: PathBuf) -> LightsLink {
    let busk = use_signal(Busk::default);
    let desk = use_signal(|| None::<PhoneDesk>);
    let chip = use_signal(|| Some(local_chip()));
    let sheet = use_signal(|| false);
    let linked = use_signal(|| false);
    let link = use_hook(|| closed(root.clone(), busk, desk, chip, sheet, linked));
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
                    let here = local_chip();
                    if chip.peek().as_ref() != Some(&here) {
                        chip.set(Some(here));
                    }
                    continue;
                };
                let now = here_ms();
                // As the link was before this came: a stalled one says so.
                let waits = echo_waits(open.desk.status(now));
                let changed = open.desk.poll(now);
                let waits = waits.max(echo_waits(open.desk.status(now)));
                link.behind.set(link.behind.get() || changed.busk);
                // Pressed just now: what comes back waits (`HOLD_ECHO_MS`).
                if link.behind.get()
                    && now - link.pressed_at.get() >= waits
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

/// The chip while Ignition runs on the phone: its words and dot.
pub fn local_chip() -> (String, String) {
    (ON_THIS_PHONE.to_owned(), "green".to_owned())
}

/// The Console's contexts on a linked phone: the busk shown is the lights
/// machine's, every press goes there.
pub fn use_remote_console(link: &LightsLink) {
    use_context_provider(|| launcher_view::BuskShared(link.busk));
    let pressing = link.clone();
    let remote = use_callback(move |press: BuskPress| pressing.press(press));
    use_context_provider(|| launcher_view::RemoteBusk(remote));
    use_link_chip(link);
}

/// The Console's chip, linked or not: what it says (`On this phone`, or
/// the link's state), a tap opening the connect sheet (and dialling again
/// while linked). The only way the sheet opens.
pub fn use_link_chip(link: &LightsLink) {
    let mut sheet = link.sheet;
    let retrying = link.clone();
    let open_sheet = use_callback(move |()| {
        retrying.retry();
        sheet.set(true);
    });
    use_context_provider(|| launcher_view::LinkChip(link.chip, Some(open_sheet)));
}

/// Ignition's pages driving the lights machine's busk over the link.
#[component]
pub fn Remote(children: Element) -> Element {
    let link: LightsLink = use_context();
    use_remote_console(&link);
    children
}

/// Ignition's pages on the phone's own Ignition, the chip saying so (a tap
/// on it opens the connect sheet).
#[component]
pub fn Local(children: Element) -> Element {
    let link: LightsLink = use_context();
    use_link_chip(&link);
    children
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

/// The connect sheet, opened only by a tap on the Console's chip: the
/// machine and the pass, typed on keys of its own (no system keyboard
/// needed), Connect; Close back to the phone, Disconnect while linked.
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
    let disconnecting = link.clone();
    let connect = move |_| {
        if let Err(why) = studio_assembly::check_lights_pass(&pass.peek()) {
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
    let keys: Vec<char> = if editing_machine() {
        NAME_KEYS.chars().collect()
    } else {
        PASS_KEYS.chars().collect()
    };
    let field = "display:flex; justify-content:space-between; align-items:center; padding:10px 12px; border:1px solid #2c2f36; border-radius:8px; font:15px 'JetBrains Mono', monospace; color:#e8eaee; background:#121318;";
    let on = "border-color:#f0a63c;";
    rsx! {
        div { "data-link-sheet": "", style: "position:absolute; inset:0; z-index:30; background:rgba(4,4,6,.92); display:flex; flex-direction:column; gap:12px; padding:20px 16px; box-sizing:border-box; font:14px system-ui, sans-serif; color:#cfd3da;",
            div { style: "display:flex; justify-content:space-between; align-items:center;",
                span { style: "font-weight:700; font-size:16px; color:#f2f3f5;", "Connect to Voyager" }
                button { "data-link-press": "close", style: "background:none; border:none; color:#9aa0aa; font-size:14px;", onclick: move |_| sheet.set(false), "Close" }
            }
            span { style: "font-size:12px; color:#8a909a;", "Optional: Ignition runs on this phone by itself. Connect to drive the lights machine's instead; the pass is on its Console, beside the venue." }
            if link.connected() {
                button { "data-link-press": "disconnect", style: "height:40px; border-radius:8px; border:1px solid #2c2f36; background:#121318; color:#e8eaee; font-weight:700;",
                    onclick: move |_| {
                        disconnecting.disconnect();
                        sheet.set(false);
                    },
                    "Disconnect · back to this phone"
                }
            }
            // The phone as the rig's backup (its lights out to the rig's
            // network): not yet.
            span { "data-link-rig": "not-yet", style: "font-size:12px; color:#6c727c;", "Send to the rig from this phone: not yet" }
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
        let kept = Settings {
            machine: "voyager.local".into(),
            pass: "K7QM-2XRD-9HTA".into(),
            me: 1234,
        };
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

    /// What the window hands the test once mounted.
    #[derive(Clone)]
    struct Out(Rc<RefCell<Option<LightsLink>>>);

    impl PartialEq for Out {
        fn eq(&self, other: &Out) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }

    /// A window holding the phone's link as the app does: the Console's
    /// chip (a button saying its words) and the sheet when it's up.
    #[component]
    fn Window(root: PathBuf, out: Out) -> Element {
        let link = use_lights_link(root);
        use_hook(|| *out.0.borrow_mut() = Some(link.clone()));
        use_link_chip(&link);
        rsx! {
            Chip {}
            if (link.sheet)() {
                ConnectSheet {}
            }
        }
    }

    #[component]
    fn Chip() -> Element {
        let launcher_view::LinkChip(words, press) = use_context();
        let said = words().map(|(words, _)| words).unwrap_or_default();
        rsx! {
            button { "data-chip": "{said}", style: "width:200px; height:40px;",
                onclick: move |_| {
                    if let Some(press) = press {
                        press.call(());
                    }
                },
                "{said}"
            }
        }
    }

    fn window(root: &Path) -> (headless_window::Headless, Out) {
        let out = Out(Rc::new(RefCell::new(None)));
        let vdom = VirtualDom::new_with_props(
            Window,
            WindowProps {
                root: root.to_path_buf(),
                out: out.clone(),
            },
        );
        let mut window = headless_window::Headless::new(vdom, (402, 874), 0.0);
        window.settle(10.0);
        (window, out)
    }

    #[test]
    fn the_app_opens_on_the_phone_with_no_sheet_even_with_a_pass_remembered() {
        let root = tempfile::tempdir().expect("a folder");
        Settings {
            machine: "voyager.local".into(),
            pass: "K7QM-2XRD-9HTA".into(),
            me: 1234,
        }
        .keep(root.path());
        let (window, out) = window(root.path());
        let link = out.0.borrow().clone().expect("mounted");
        assert!(window.find("[data-link-sheet]").is_none(), "no sheet opens by itself");
        assert!(!link.connected(), "remembered isn't connected");
        assert!(
            window.find("[data-chip=\"On\u{a0}this\u{a0}phone\"]").is_some(),
            "the chip says the phone runs it"
        );
        assert_eq!(
            link.settings().map(|s| s.machine),
            Some("voyager.local".to_owned()),
            "the sheet starts from what was remembered"
        );
    }

    #[test]
    fn connecting_is_opt_in_from_the_chip_and_close_goes_back() {
        let root = tempfile::tempdir().expect("a folder");
        let (mut window, out) = window(root.path());
        let link = out.0.borrow().clone().expect("mounted");
        let chip = window.middle("[data-chip]").expect("the chip");
        window.down(chip, 20.0);
        window.up(chip, 40.0);
        window.settle(60.0);
        assert!(window.find("[data-link-sheet]").is_some(), "a tap on the chip opens the sheet");
        assert!(
            window.find("[data-link-rig=not-yet]").is_some(),
            "sending to the rig is marked not yet"
        );
        assert!(!link.connected(), "opening the sheet connects nothing");
        let close = window.middle("[data-link-press=close]").expect("Close");
        window.down(close, 80.0);
        window.up(close, 100.0);
        window.settle(120.0);
        assert!(window.find("[data-link-sheet]").is_none(), "Close goes back to the phone");
        assert!(!link.connected());
    }

    #[test]
    fn a_phone_is_never_the_lights_machine() {
        assert!((0..100).map(|_| fresh_id()).all(|id| id != ignition_link::DESK.0 && id != 0));
    }

    #[test]
    fn a_slow_link_s_echo_waits_for_the_press_to_get_there_and_back() {
        assert_eq!(echo_waits(Status::Up { rtt_ms: 12.0 }), HOLD_ECHO_MS);
        assert_eq!(echo_waits(Status::Up { rtt_ms: 400.0 }), 800.0);
        assert_eq!(echo_waits(Status::Late { quiet_ms: 900.0 }), 1800.0);
    }
}
