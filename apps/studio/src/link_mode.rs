//! The mode selector at the top right of the window's bar: who moves the
//! transport, whether songs are heard by their reference, and how
//! following goes, at a glance.
//!
//! Old Studio's "Stems | Reference" switch sat at the right end of the
//! song-tabs bar, and its mode picker was a face (the mode's name over
//! "Mode") opening a menu of options (`shell.rs`'s `Modes`, `mode_option`);
//! this is both. The three ways of working with Ableton are one switch
//! (`transport_link.set_link_mode`): Follow Ableton, Remote Ableton (follow
//! and control) and Detached (Studio's own transport, Ableton left alone,
//! the link kept). Reference mode is a toggle beside them, on in any of
//! the three: each song's reference alone (`perform.hear`). With no link
//! at all the mode is Local. A dot says how following goes
//! (`transport_link::Following::health`); the numbers are in the menu, so
//! the bar stays small. Every window has one, reading the one engine.
//!
//! What it shows and what each choice does are pure ([`mode`],
//! [`details`], [`items`], [`actions`]), tested here; the components only
//! draw them.

use dioxus::prelude::*;
use setlist::Hearing;
use transport_link::{Following, Health, LinkMode, Lock, Place, Role};

/// What the selector names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Studio's own transport, nothing ever linked.
    Local,
    Follow,
    Remote,
    /// Studio's own transport, the link kept.
    Detached,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Local => "Local",
            Mode::Follow => "Follow Ableton",
            Mode::Remote => "Remote Ableton",
            Mode::Detached => "Detached",
        }
    }
}

/// Whether anything is linked: followed now, or let go of and kept.
fn linked(following: &Following) -> bool {
    following.lock.is_some() || following.detached
}

/// The mode now.
pub fn mode(following: &Following) -> Mode {
    match following.link_mode() {
        LinkMode::Follow => Mode::Follow,
        LinkMode::Remote => Mode::Remote,
        LinkMode::Detached if linked(following) => Mode::Detached,
        LinkMode::Detached => Mode::Local,
    }
}

/// Whether another program's clock is followed: the tempo is then its, not
/// the song's.
pub fn follows(following: &Following) -> bool {
    match mode(following) {
        Mode::Follow | Mode::Remote => true,
        Mode::Local | Mode::Detached => false,
    }
}

/// The mode now as the device modes name it (Control · Synced · Follow ·
/// Full, `docs/devices-and-modes.md`): Remote Ableton and Detached are
/// settings inside Follow and Full, the Reference toggle rides in both.
pub fn device_mode(following: &Following, hearing: Hearing) -> launcher_model::device_mode::DeviceMode {
    use launcher_model::device_mode::{DeviceMode, LinkMode as Link};
    let link = match mode(following) {
        Mode::Local => Link::Local,
        Mode::Follow => Link::FollowAbleton,
        Mode::Remote => Link::RemoteAbleton,
        Mode::Detached => Link::Detached,
    };
    DeviceMode::from_link(link, hearing.is_reference())
}

/// The dot's colour: green, amber, red, grey.
pub fn dot(health: Health) -> &'static str {
    match health {
        Health::Good => "#22c55e",
        Health::Late => "#f59e0b",
        Health::Lost => "#ef4444",
        Health::Off => "#6b7280",
    }
}

/// Detached from a link: Ignition plays on its own, Ableton left alone.
pub const DETACHED: &str = "#60a5fa";

/// The face's dot: following's health, or detached's own colour (not the
/// grey of no link at all).
pub fn face_colour(following: &Following) -> &'static str {
    if mode(following) == Mode::Detached {
        DETACHED
    } else {
        dot(following.health())
    }
}

/// What one press on the face does: Follow and Detached swap (the show's
/// two), anything else opens the menu.
pub fn face_press(following: &Following) -> Option<Choice> {
    match mode(following) {
        Mode::Follow => Some(Choice::Detached),
        Mode::Detached => Some(Choice::Follow),
        Mode::Remote | Mode::Local => None,
    }
}

/// Under the mode's name on the face: where Ableton is, or "Mode";
/// "Reference" first in reference mode.
pub fn subtitle(following: &Following, hearing: Hearing, song: Option<&str>) -> String {
    let under = where_ableton_is(following, song);
    match hearing {
        Hearing::Reference | Hearing::ReferenceWithGuide if under == "Mode" => "Reference audio".to_owned(),
        Hearing::Reference | Hearing::ReferenceWithGuide => format!("Reference · {under}"),
        Hearing::Stems => under,
    }
}

fn where_ableton_is(following: &Following, song: Option<&str>) -> String {
    if following.detached {
        return "Ableton left alone".to_owned();
    }
    match (following.lock, following.place) {
        (None, _) => "Mode".to_owned(),
        (Some(Lock::Seeking), _) => "waiting for Ableton".to_owned(),
        (Some(Lock::Lost), _) => "Ableton lost".to_owned(),
        (_, Some(Place::Between)) => "between songs".to_owned(),
        (_, Some(Place::Song { .. })) => song.unwrap_or("a song").to_owned(),
        (_, _) => "Ableton".to_owned(),
    }
}

fn ms(value: Option<f64>, signed: bool) -> String {
    match value {
        Some(value) if signed => format!("{value:+.1} ms"),
        Some(value) => format!("{value:.1} ms"),
        None => "–".to_owned(),
    }
}

/// How following goes, in numbers: the menu's head.
pub fn details(following: &Following, song: Option<&str>) -> Vec<(&'static str, String)> {
    let link = match following.lock {
        None => "off",
        Some(Lock::Seeking) => "waiting for Ableton",
        Some(Lock::Locked) => "connected",
        Some(Lock::Riding) => "riding a gap",
        Some(Lock::Lost) => "lost",
    };
    let mut rows = vec![("Link", link.to_owned())];
    if following.lock.is_none() {
        return rows;
    }
    let seconds = |seconds: f64| format!("{}:{:05.2}", (seconds / 60.0).floor(), seconds % 60.0);
    let place = match following.place {
        Some(Place::Song { seconds: at, .. }) => format!("{}, {}", song.unwrap_or("a song"), seconds(at)),
        Some(Place::Between) => "between songs".to_owned(),
        Some(Place::Unknown { .. }) => "not known".to_owned(),
        None => "–".to_owned(),
    };
    let beats = following
        .position
        .map_or_else(|| "–".to_owned(), |beats| format!("beat {beats:.2}"));
    rows.extend([
        (
            "Ableton",
            format!("{place} ({beats}), {}", if following.playing { "playing" } else { "stopped" }),
        ),
        (
            "Last message",
            following
                .quiet_ms
                .map_or_else(|| "–".to_owned(), |quiet| format!("{quiet:.0} ms ago")),
        ),
        ("Link latency", ms(following.late_ms, false)),
        ("Follow error", ms(following.error_ms, true)),
    ]);
    // Following by rate (OSC): how hard Studio is pulled onto Ableton, and
    // how often it had to jump.
    if let Some(ppm) = following.rate_ppm {
        rows.push((
            "Correction",
            format!(
                "{ppm:+.0} ppm, {} seek{}",
                following.seeks,
                if following.seeks == 1 { "" } else { "s" }
            ),
        ));
    }
    if following.role == Role::Remote {
        let commands = match (following.asked, following.unheard) {
            (true, _) => "sent, waiting",
            (false, true) => "not taken by Ableton",
            (false, false) => "taken",
        };
        rows.push(("Commands", commands.to_owned()));
    }
    rows
}

/// What can be picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Follow,
    Remote,
    Detached,
    /// Reference mode on or off.
    Reference(bool),
    /// The follow offset a step later (`true`) or earlier.
    Offset {
        later: bool,
    },
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub choice: Choice,
    pub label: &'static str,
    /// The mode now (or reference mode on).
    pub on: bool,
    pub enabled: bool,
}

/// The menu: the three modes, then reference mode's toggle. Following
/// needs a link (one is followed, or let go of); Remote a remote known.
pub fn items(following: &Following, hearing: Hearing) -> Vec<Item> {
    let now = mode(following);
    let linked = linked(following);
    let item = |choice, label, on, enabled| Item {
        choice,
        label,
        on,
        enabled,
    };
    let reference = hearing.is_reference();
    vec![
        item(Choice::Follow, "Follow Ableton", now == Mode::Follow, linked),
        item(
            Choice::Remote,
            "Remote Ableton",
            now == Mode::Remote,
            linked && following.remote_known,
        ),
        item(Choice::Detached, "Detached", matches!(now, Mode::Detached | Mode::Local), true),
        item(
            Choice::Reference(!reference),
            if reference { "Reference audio: on" } else { "Reference audio: off" },
            reference,
            true,
        ),
    ]
}

/// How far one press of the follow offset's buttons moves it, ms.
pub const OFFSET_STEP_MS: f64 = 5.0;

/// The follow offset a step from `now`, on the step's grid (60 → 65, 11.6
/// → 15), within what the link takes.
pub fn offset_after(now: f64, later: bool) -> f64 {
    let step = if later { OFFSET_STEP_MS } else { -OFFSET_STEP_MS };
    let on_grid = (now / OFFSET_STEP_MS).round() * OFFSET_STEP_MS;
    (on_grid + step).clamp(-transport_link::FOLLOW_OFFSET_MAX_MS, transport_link::FOLLOW_OFFSET_MAX_MS)
}

/// The follow offset, in words: how much later Ableton's sound is than
/// the place it sends.
pub fn offset_words(ms: f64) -> String {
    if ms.abs() < 0.05 {
        "none".to_owned()
    } else {
        format!("{ms:+.0} ms (Ableton heard later)")
    }
}

/// What a choice does: link actions for the engine, and how songs are
/// heard. The modes keep their settings (the port, the remote), so each
/// is the mode alone; the offset moves a step from `offset_ms`.
pub fn actions(choice: Choice, offset_ms: f64, password: Option<&str>) -> (Vec<transport_link::LinkAction>, Option<Hearing>) {
    use transport_link::LinkAction;
    let set = |mode, password: Option<&str>| {
        vec![LinkAction::SetMode {
            mode,
            port: None,
            host: None,
            remote_port: None,
            password: password.map(String::from),
        }]
    };
    match choice {
        Choice::Follow => (set(LinkMode::Follow, None), None),
        // Refused (locked) without the password: following stays.
        Choice::Remote => (set(LinkMode::Remote, password), None),
        Choice::Detached => (set(LinkMode::Detached, None), None),
        Choice::Reference(on) => (Vec::new(), Some(if on { Hearing::Reference } else { Hearing::Stems })),
        Choice::Offset { later } => (
            vec![LinkAction::SetFollowOffset {
                ms: offset_after(offset_ms, later),
            }],
            None,
        ),
    }
}

// ── on screen ────────────────────────────────────────────────────────────

/// How wide the face is in the bar: one icon, as Signal's top bar's
/// status icons (`signal-live-view`'s `tablet/status.rs`).
pub const FACE_WIDTH: f64 = 44.0;

// Old Studio's chrome (`shell.rs`, `chrome.rs`).
const BAR_BG: &str = "#17181b";
const RULE: &str = "#2a2c31";
const TEXT: &str = "#e5e7eb";
const DIM: &str = "#8b9099";
const RAISED: &str = "#26292f";
/// The face while Ignition sends Live play, stop and seek: unmistakable.
pub const CONTROLLING: &str = "#dc2626";

/// The face in the bar: an icon in the mode's colour, as Signal's status
/// icons, its name and where Ableton is in its title. Pressing it opens the
/// menu ([`Menu`]), where the modes are.
#[component]
pub fn Face(
    following: ReadSignal<Following>,
    hearing: ReadSignal<Hearing>,
    song: ReadSignal<Option<String>>,
    open: Signal<bool>,
) -> Element {
    let following = following();
    let now = mode(&following);
    let colour = face_colour(&following);
    let under = subtitle(&following, hearing(), song().as_deref());
    let controlling = now == Mode::Remote;
    let bg = match (controlling, open()) {
        (true, _) => CONTROLLING,
        (false, true) => RAISED,
        (false, false) => "transparent",
    };
    let ink = if controlling { TEXT } else { colour };
    let name = if controlling { "CONTROLLING LIVE" } else { now.label() };
    let mut open = open;
    rsx! {
        div {
            style: "flex:none; width:{FACE_WIDTH}px; height:100%; display:flex; align-items:center; justify-content:center; \
                    background:{bg}; cursor:pointer;",
            "data-link-mode": "{now.label()}",
            "data-controlling-live": controlling,
            "data-link-menu": "",
            title: "{name} · {under}",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| open.toggle(),
            svg { key: "{ink}", width: "17", height: "17", view_box: "0 0 16 16",
                circle { cx: "8", cy: "8", r: "6.2", fill: "none", stroke: ink, stroke_width: "1.4"
            }
                path { d: "M5 9.5 7 7.5l1.6 1.6L11.5 6", fill: "none", stroke: ink, stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" }
            }
        }
    }
}

/// The menu, at the window's top right: how following goes, in numbers,
/// then the modes, then Detach or Re-attach. A click outside closes it.
#[component]
pub fn Menu(
    following: ReadSignal<Following>,
    hearing: ReadSignal<Hearing>,
    song: ReadSignal<Option<String>>,
    open: Signal<bool>,
    offset: ReadSignal<f64>,
    on_choose: EventHandler<Choice>,
    on_unlock: EventHandler<String>,
) -> Element {
    let mut open = open;
    // Remote Ableton asks for its password first (wrong or none: following stays).
    let mut asking = use_signal(|| false);
    let mut typed = use_signal(String::new);
    if !open() {
        return rsx! {};
    }
    let following = following();
    let rows = details(&following, song().as_deref());
    let menu = items(&following, hearing());
    let colour = dot(following.health());
    rsx! {
        components::OnTop { on_close: move |()| open.set(false) }
        div { style: "position:absolute; inset:0; z-index:40;", onclick: move |_| open.set(false) }
        div {
            style: "position:absolute; top:4px; right:8px; z-index:41; width:300px; padding:6px; background:{BAR_BG}; border:1px solid {RULE}; \
                    border-radius:12px; display:flex; flex-direction:column; gap:2px; box-shadow:0 10px 30px rgba(0,0,0,0.5);",
            div {
                style: "display:flex; flex-direction:column; gap:3px; padding:8px 10px 10px 10px; border-bottom:1px solid {RULE}; margin-bottom:4px;",
                for (label, value) in rows {
                    div {
                        style: "display:flex; gap:10px; font-size:11px; line-height:15px;",
                        span { style: "flex:none; width:82px; color:{DIM}; font-weight:600;", "{label}" }
                        span { style: "flex:1 1 0; min-width:0; color:{TEXT};", "{value}" }
                    }
                }
                div {
                    style: "display:flex; align-items:center; gap:6px; font-size:11px; color:{DIM}; margin-top:2px;",
                    div { style: "width:8px; height:8px; border-radius:4px; background:{colour};" }
                    "{health_words(following.health())}"
                }
                // The follow offset, nudged a step at a time (the menu stays
                // open while it's tuned by ear).
                if linked(&following) {
                    div {
                        style: "display:flex; align-items:center; gap:6px; font-size:11px; line-height:15px; margin-top:4px;",
                        span { style: "flex:none; width:82px; color:{DIM}; font-weight:600;", "Follow offset" }
                        button {
                            style: "{STEP_STYLE}",
                            title: "Ableton heard {OFFSET_STEP_MS} ms sooner",
                            onclick: move |event| {
                                event.stop_propagation();
                                on_choose.call(Choice::Offset { later: false });
                            },
                            "−"
                        }
                        span { style: "flex:1 1 0; min-width:0; color:{TEXT}; text-align:center;", "{offset_words(offset())}" }
                        button {
                            style: "{STEP_STYLE}",
                            title: "Ableton heard {OFFSET_STEP_MS} ms later",
                            onclick: move |event| {
                                event.stop_propagation();
                                on_choose.call(Choice::Offset { later: true });
                            },
                            "+"
                        }
                    }
                }
            }
            for item in menu {
                button {
                    style: "{option_style(item.on, item.enabled)}",
                    disabled: !item.enabled,
                    onclick: move |event| {
                        if !item.enabled {
                            return;
                        }
                        if item.choice == Choice::Remote && !item.on {
                            event.stop_propagation();
                            typed.set(String::new());
                            asking.set(true);
                            return;
                        }
                        on_choose.call(item.choice);
                        open.set(false);
                    },
                    "{item.label}"
                }
                if item.choice == Choice::Remote && asking() {
                    div {
                        style: "display:flex; gap:6px; padding:4px 10px 8px 10px; align-items:center;",
                        "data-remote-password": "",
                        onclick: move |event| event.stop_propagation(),
                        input {
                            r#type: "password",
                            placeholder: "Password to control Live",
                            autofocus: true,
                            value: "{typed}",
                            style: "flex:1 1 0; min-width:0; height:30px; padding:0 8px; border:1px solid {RULE}; border-radius:6px; background:#0f1012; color:{TEXT}; font-family:inherit; font-size:13px;",
                            oninput: move |event| typed.set(event.value()),
                            onkeydown: move |event| {
                                if event.key().to_string() == "Enter" {
                                    on_unlock.call(typed());
                                    asking.set(false);
                                    open.set(false);
                                } else if event.key().to_string() == "Escape" {
                                    asking.set(false);
                                }
                            },
                        }
                        button {
                            style: "{STEP_STYLE} width:auto; padding:0 10px; background:{CONTROLLING};",
                            onclick: move |_| {
                                on_unlock.call(typed());
                                asking.set(false);
                                open.set(false);
                            },
                            "Control"
                        }
                    }
                }
            }
        }
    }
}

/// A follow offset button.
const STEP_STYLE: &str = "flex:none; width:26px; height:22px; border:1px solid #2a2c31; border-radius:6px; background:#26292f; color:#e5e7eb; \
                          font-family:inherit; font-size:13px; font-weight:700; cursor:pointer; padding:0;";

fn health_words(health: Health) -> &'static str {
    match health {
        Health::Good => "following within 23 ms",
        Health::Late => "late, or off by more than 23 ms",
        Health::Lost => "no messages from Ableton",
        Health::Off => "Studio's own engine",
    }
}

/// Old Studio's `mode_option`, a disabled one fainter.
fn option_style(on: bool, enabled: bool) -> String {
    let (bg, fg) = match (on, enabled) {
        (true, _) => ("#2a2d33", TEXT),
        (false, true) => ("transparent", DIM),
        (false, false) => ("transparent", "#4b5058"),
    };
    format!(
        "min-height:44px; padding:0 14px; border:none; border-radius:8px; display:flex; align-items:center; justify-content:flex-start; text-align:left; \
         background:{bg}; color:{fg}; font-family:inherit; font-size:14px; font-weight:600; cursor:{};",
        if enabled { "pointer" } else { "default" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use transport_link::LinkAction;

    fn remote() -> Following {
        Following {
            lock: Some(Lock::Locked),
            playing: true,
            position: Some(8_785.0),
            place: Some(Place::Song { entry: 19, seconds: 3.934 }),
            role: Role::Remote,
            remote_known: true,
            quiet_ms: Some(4.0),
            late_ms: Some(1.2),
            error_ms: Some(0.3),
            rate_ppm: Some(-82.4),
            seeks: 1,
            ..Following::default()
        }
    }

    /// The show's two modes, one press each; detached its own colour, not
    /// the grey of no link; following, an old unheard command isn't amber.
    #[test]
    fn one_press_swaps_follow_and_detached_and_the_colour_says_which() {
        let follow = Following {
            role: Role::Follow,
            ..remote()
        };
        assert_eq!(face_press(&follow), Some(Choice::Detached));
        let detached = Following { detached: true, ..follow };
        assert_eq!(face_press(&detached), Some(Choice::Follow));
        assert_eq!(face_press(&remote()), None, "remote: the menu");
        assert_eq!(face_press(&Following::default()), None, "no link: the menu");
        assert_eq!(face_colour(&detached), DETACHED);
        assert_ne!(face_colour(&detached), face_colour(&Following::default()));
        assert_eq!(face_colour(&Following { unheard: true, ..follow }), dot(Health::Good));
    }

    #[test]
    fn the_mode_shown() {
        assert_eq!(mode(&Following::default()), Mode::Local);
        assert_eq!(mode(&remote()), Mode::Remote);
        assert_eq!(
            mode(&Following {
                role: Role::Follow,
                ..remote()
            }),
            Mode::Follow
        );
        assert_eq!(
            mode(&Following {
                detached: true,
                ..remote()
            }),
            Mode::Detached
        );
        assert_eq!(Mode::Detached.label(), "Detached");
    }

    #[test]
    fn the_device_mode_now() {
        use launcher_model::device_mode::Mode as Device;
        let now = |following: &Following, hearing| device_mode(following, hearing);
        assert_eq!(now(&Following::default(), Hearing::Stems).mode, Device::Full);
        let controlled = now(&remote(), Hearing::Reference);
        assert_eq!(
            (controlled.mode, controlled.control_ableton, controlled.reference),
            (Device::Follow, true, true)
        );
        let detached = now(
            &Following {
                detached: true,
                ..remote()
            },
            Hearing::Stems,
        );
        assert_eq!((detached.mode, detached.keep_ableton_link), (Device::Full, true));
        assert_eq!(
            now(
                &Following {
                    role: Role::Follow,
                    ..remote()
                },
                Hearing::Stems
            )
            .mode,
            Device::Follow
        );
    }

    #[test]
    fn the_dot_and_the_face() {
        assert_eq!(dot(remote().health()), "#22c55e");
        assert_eq!(
            dot(Following {
                error_ms: Some(40.0),
                ..remote()
            }
            .health()),
            "#f59e0b"
        );
        assert_eq!(
            dot(Following {
                lock: Some(Lock::Lost),
                ..remote()
            }
            .health()),
            "#ef4444"
        );
        assert_eq!(
            dot(Following {
                detached: true,
                ..remote()
            }
            .health()),
            "#6b7280"
        );
        assert_eq!(subtitle(&remote(), Hearing::Stems, Some("Sleeptalker")), "Sleeptalker");
        assert_eq!(
            subtitle(&remote(), Hearing::Reference, Some("Sleeptalker")),
            "Reference · Sleeptalker",
            "reference mode in any mode"
        );
        assert_eq!(subtitle(&Following::default(), Hearing::Stems, None), "Mode");
        assert_eq!(subtitle(&Following::default(), Hearing::Reference, None), "Reference audio");
        assert_eq!(
            subtitle(
                &Following {
                    detached: true,
                    ..remote()
                },
                Hearing::Stems,
                None
            ),
            "Ableton left alone"
        );
        assert_eq!(
            subtitle(
                &Following {
                    lock: Some(Lock::Seeking),
                    ..remote()
                },
                Hearing::Stems,
                None
            ),
            "waiting for Ableton"
        );
        assert_eq!(
            subtitle(
                &Following {
                    place: Some(Place::Between),
                    ..remote()
                },
                Hearing::Stems,
                None
            ),
            "between songs"
        );
    }

    #[test]
    fn the_numbers() {
        let rows = details(&remote(), Some("Sleeptalker"));
        let row = |name: &str| rows.iter().find(|(label, _)| *label == name).map(|(_, value)| value.clone());
        assert_eq!(row("Link").as_deref(), Some("connected"));
        assert_eq!(row("Ableton").as_deref(), Some("Sleeptalker, 0:03.93 (beat 8785.00), playing"));
        assert_eq!(row("Last message").as_deref(), Some("4 ms ago"));
        assert_eq!(row("Link latency").as_deref(), Some("1.2 ms"));
        assert_eq!(row("Follow error").as_deref(), Some("+0.3 ms"));
        assert_eq!(
            row("Correction").as_deref(),
            Some("-82 ppm, 1 seek"),
            "the rate Studio plays at to keep with Ableton"
        );
        assert!(
            details(
                &Following {
                    rate_ppm: None,
                    ..remote()
                },
                None
            )
            .iter()
            .all(|(label, _)| *label != "Correction"),
            "not following by rate: no row"
        );
        assert_eq!(row("Commands").as_deref(), Some("taken"));
        assert_eq!(
            details(&Following { unheard: true, ..remote() }, None).last().unwrap().1,
            "not taken by Ableton"
        );
        assert_eq!(
            details(&Following::default(), None),
            vec![("Link", "off".to_owned())],
            "no link: nothing more"
        );
        assert!(
            row("Commands").is_some()
                && details(
                    &Following {
                        role: Role::Follow,
                        ..remote()
                    },
                    None
                )
                .iter()
                .all(|(label, _)| *label != "Commands")
        );
    }

    #[test]
    fn the_menu() {
        let labels = |menu: Vec<Item>| menu.iter().map(|item| (item.label, item.on, item.enabled)).collect::<Vec<_>>();
        assert_eq!(
            labels(items(&remote(), Hearing::Stems)),
            [
                ("Follow Ableton", false, true),
                ("Remote Ableton", true, true),
                ("Detached", false, true),
                ("Reference audio: off", false, true)
            ]
        );
        assert_eq!(
            labels(items(&Following::default(), Hearing::Reference)),
            [
                ("Follow Ableton", false, false),
                ("Remote Ableton", false, false),
                ("Detached", true, true),
                ("Reference audio: on", true, true)
            ],
            "no link: following can't be picked; reference mode on its own"
        );
        let detached = items(
            &Following {
                detached: true,
                ..remote()
            },
            Hearing::Reference,
        );
        assert!(
            detached[0].enabled && detached[1].enabled && detached[2].on,
            "detached: back to either in one move"
        );
        assert_eq!(detached[3].choice, Choice::Reference(false), "the toggle turns it off");
        let follow_only = items(
            &Following {
                role: Role::Follow,
                remote_known: false,
                ..remote()
            },
            Hearing::Stems,
        );
        assert!(!follow_only[1].enabled, "no remote known: Remote can't be picked");
    }

    #[test]
    fn each_choice_s_actions() {
        let set = |mode, password: Option<&str>| {
            vec![LinkAction::SetMode {
                mode,
                port: None,
                host: None,
                remote_port: None,
                password: password.map(String::from),
            }]
        };
        assert_eq!(
            actions(Choice::Follow, 0.0, Some("Ableton")),
            (set(LinkMode::Follow, None), None),
            "following never carries the password"
        );
        assert_eq!(
            actions(Choice::Remote, 0.0, None),
            (set(LinkMode::Remote, None), None),
            "refused by the link: locked"
        );
        assert_eq!(
            actions(Choice::Remote, 0.0, Some("Ableton")),
            (set(LinkMode::Remote, Some("Ableton")), None)
        );
        assert_eq!(actions(Choice::Detached, 0.0, None), (set(LinkMode::Detached, None), None));
        assert_eq!(actions(Choice::Reference(true), 0.0, None), (vec![], Some(Hearing::Reference)));
        assert_eq!(actions(Choice::Reference(false), 0.0, None), (vec![], Some(Hearing::Stems)));
        assert_eq!(
            actions(Choice::Offset { later: true }, 60.0, None),
            (vec![LinkAction::SetFollowOffset { ms: 65.0 }], None)
        );
        assert_eq!(
            actions(Choice::Offset { later: false }, 60.0, None),
            (vec![LinkAction::SetFollowOffset { ms: 55.0 }], None)
        );
    }

    /// The recital's 60 ms was set by an agent (`transport_link.set_follow_offset`)
    /// and the setlist file; the menu nudges it by ear, a step at a time.
    #[test]
    fn the_follow_offset_moves_a_step_on_its_grid_within_a_second() {
        assert_eq!(offset_after(60.0, true), 65.0);
        assert_eq!(offset_after(11.6, true), 15.0, "onto the grid");
        assert_eq!(offset_after(0.0, false), -5.0, "earlier than the place sent is allowed");
        assert_eq!(
            offset_after(998.0, true),
            transport_link::FOLLOW_OFFSET_MAX_MS,
            "never past what the link takes"
        );
        assert!(
            transport_link::Link::default()
                .apply(&LinkAction::SetFollowOffset {
                    ms: offset_after(-1_000.0, false)
                })
                .is_ok()
        );
        assert_eq!(offset_words(60.0), "+60 ms (Ableton heard later)");
        assert_eq!(offset_words(0.0), "none");
    }
}
