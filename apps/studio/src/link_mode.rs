//! The mode selector at the top right of the window's bar: who moves the
//! transport and what Studio hears, and how following goes, at a glance.
//!
//! Old Studio's "Stems | Reference" switch sat at the right end of the
//! song-tabs bar, and its mode picker was a face (the mode's name over
//! "Mode") opening a menu of options (`shell.rs`'s `Modes`, `mode_option`);
//! this is both, with the transport link's modes beside Reference:
//! Local (Studio's engine), Reference (it, hearing every song by its
//! stereo reference: the setlist's `hear`), Follow Ableton, Remote Ableton
//! (follow and control), and Detached (let go of for now, the link kept).
//! A dot says how following goes (`transport_link::Following::health`);
//! the numbers are in the menu, so the bar stays small. Every window has
//! one, reading the one engine.
//!
//! What it shows and what each choice does are pure ([`mode`],
//! [`details`], [`items`], [`actions`]), tested here; the components only
//! draw them.

use dioxus::prelude::*;
use setlist::Hearing;
use transport_link::{Following, Health, Lock, Place, Role};

/// What the selector names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Local,
    Reference,
    Follow,
    Remote,
    /// Let go of, the role it had kept.
    Detached(Role),
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Local => "Local",
            Mode::Reference => "Reference",
            Mode::Follow => "Follow Ableton",
            Mode::Remote => "Remote Ableton",
            Mode::Detached(_) => "Detached",
        }
    }
}

/// The mode now: detached first, then who moves the transport; Studio's
/// own engine hearing references is Reference.
pub fn mode(following: &Following, hearing: Hearing) -> Mode {
    if following.detached {
        return Mode::Detached(following.role);
    }
    match (following.role, hearing) {
        (Role::Local, Hearing::Reference) => Mode::Reference,
        (Role::Local, Hearing::Stems) => Mode::Local,
        (Role::Follow, _) => Mode::Follow,
        (Role::Remote, _) => Mode::Remote,
    }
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

/// Under the mode's name on the face: where Ableton is, or "Mode".
pub fn subtitle(following: &Following, song: Option<&str>) -> String {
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
    Local,
    Reference,
    Follow,
    Remote,
    Detach,
    Attach,
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub choice: Choice,
    pub label: &'static str,
    /// The mode now.
    pub on: bool,
    pub enabled: bool,
}

/// The menu: the four modes, then Detach or Re-attach. Following needs a
/// link (one is followed, or let go of); Remote a remote known.
pub fn items(following: &Following, hearing: Hearing) -> Vec<Item> {
    let now = mode(following, hearing);
    let linked = following.lock.is_some() || following.detached;
    let item = |choice, label, on, enabled| Item {
        choice,
        label,
        on,
        enabled,
    };
    let mut menu = vec![
        item(Choice::Local, "Local", now == Mode::Local, true),
        item(Choice::Reference, "Reference", now == Mode::Reference, true),
        item(Choice::Follow, "Follow Ableton", now == Mode::Follow, linked),
        item(
            Choice::Remote,
            "Remote Ableton",
            now == Mode::Remote,
            linked && following.remote_known,
        ),
    ];
    if following.detached {
        menu.push(item(Choice::Attach, "Re-attach", false, true));
    } else if linked {
        menu.push(item(Choice::Detach, "Detach", false, true));
    }
    menu
}

/// What a choice does, in order: link actions for the engine, then what
/// the setlist hears. Local and Reference let go of what's followed (it's
/// kept: Re-attach is one click).
pub fn actions(choice: Choice) -> (Vec<transport_link::LinkAction>, Option<Hearing>) {
    use transport_link::LinkAction;
    match choice {
        Choice::Local => (vec![LinkAction::SetRole { role: Role::Local }], Some(Hearing::Stems)),
        Choice::Reference => (vec![LinkAction::SetRole { role: Role::Local }], Some(Hearing::Reference)),
        Choice::Follow => (vec![LinkAction::SetRole { role: Role::Follow }], None),
        Choice::Remote => (vec![LinkAction::SetRole { role: Role::Remote }], None),
        Choice::Detach => (vec![LinkAction::Detach], None),
        Choice::Attach => (vec![LinkAction::Attach], None),
    }
}

// ── on screen ────────────────────────────────────────────────────────────

/// How wide the face is in the bar.
pub const FACE_WIDTH: f64 = 168.0;

// Old Studio's chrome (`shell.rs`, `chrome.rs`).
const BAR_BG: &str = "#17181b";
const RULE: &str = "#2a2c31";
const TEXT: &str = "#e5e7eb";
const DIM: &str = "#8b9099";
const RAISED: &str = "#26292f";

/// The face in the bar: the dot, the mode's name, and under it where
/// Ableton is. Pressing it opens the menu ([`Menu`]).
#[component]
pub fn Face(
    following: ReadSignal<Following>,
    hearing: ReadSignal<Hearing>,
    song: ReadSignal<Option<String>>,
    open: Signal<bool>,
) -> Element {
    let following = following();
    let now = mode(&following, hearing());
    let colour = dot(following.health());
    let under = subtitle(&following, song().as_deref());
    let (bg, fg) = if open() { (RAISED, TEXT) } else { ("transparent", DIM) };
    let mut open = open;
    rsx! {
        div {
            style: "flex:none; width:{FACE_WIDTH}px; height:100%; display:flex; align-items:center; gap:8px; padding:0 10px; box-sizing:border-box; \
                    border-left:1px solid #23262b; background:{bg}; color:{fg}; cursor:pointer; overflow:hidden;",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| open.toggle(),
            div { style: "flex:none; width:10px; height:10px; border-radius:5px; background:{colour};" }
            div {
                style: "flex:1 1 0; min-width:0; display:flex; flex-direction:column; gap:1px; overflow:hidden;",
                span { style: "font-size:13px; line-height:16px; font-weight:700; color:{TEXT}; white-space:nowrap; overflow:hidden;", "{now.label()}" }
                span { style: "font-size:10px; line-height:12px; font-weight:600; white-space:nowrap; overflow:hidden;", "{under}" }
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
    on_choose: EventHandler<Choice>,
) -> Element {
    let mut open = open;
    if !open() {
        return rsx! {};
    }
    let following = following();
    let rows = details(&following, song().as_deref());
    let menu = items(&following, hearing());
    let colour = dot(following.health());
    rsx! {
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
            }
            for item in menu {
                button {
                    style: "{option_style(item.on, item.enabled)}",
                    disabled: !item.enabled,
                    onclick: move |_| {
                        if item.enabled {
                            on_choose.call(item.choice);
                            open.set(false);
                        }
                    },
                    "{item.label}"
                }
            }
        }
    }
}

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

    #[test]
    fn the_mode_shown() {
        assert_eq!(mode(&Following::default(), Hearing::Stems), Mode::Local);
        assert_eq!(mode(&Following::default(), Hearing::Reference), Mode::Reference);
        assert_eq!(mode(&remote(), Hearing::Stems), Mode::Remote);
        assert_eq!(
            mode(
                &Following {
                    role: Role::Follow,
                    ..remote()
                },
                Hearing::Reference
            ),
            Mode::Follow,
            "following, what's heard is Ableton's"
        );
        let detached = Following {
            detached: true,
            ..remote()
        };
        assert_eq!(mode(&detached, Hearing::Stems), Mode::Detached(Role::Remote));
        assert_eq!(Mode::Detached(Role::Remote).label(), "Detached");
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
        assert_eq!(subtitle(&remote(), Some("Sleeptalker")), "Sleeptalker");
        assert_eq!(subtitle(&Following::default(), None), "Mode");
        assert_eq!(
            subtitle(
                &Following {
                    lock: Some(Lock::Seeking),
                    ..remote()
                },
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
                ("Local", false, true),
                ("Reference", false, true),
                ("Follow Ableton", false, true),
                ("Remote Ableton", true, true),
                ("Detach", false, true)
            ]
        );
        assert_eq!(
            labels(items(&Following::default(), Hearing::Stems)),
            [
                ("Local", true, true),
                ("Reference", false, true),
                ("Follow Ableton", false, false),
                ("Remote Ableton", false, false)
            ],
            "no link: following can't be picked, and there's nothing to detach"
        );
        let detached = items(
            &Following {
                detached: true,
                ..remote()
            },
            Hearing::Stems,
        );
        assert_eq!(detached.last().map(|item| item.label), Some("Re-attach"));
        assert!(detached.iter().all(|item| !item.on), "detached is none of the four");
        let follow_only = items(
            &Following {
                role: Role::Follow,
                remote_known: false,
                ..remote()
            },
            Hearing::Stems,
        );
        assert!(!follow_only[3].enabled, "no remote known: Remote can't be picked");
    }

    #[test]
    fn each_choice_s_actions() {
        assert_eq!(
            actions(Choice::Local),
            (vec![LinkAction::SetRole { role: Role::Local }], Some(Hearing::Stems))
        );
        assert_eq!(
            actions(Choice::Reference),
            (vec![LinkAction::SetRole { role: Role::Local }], Some(Hearing::Reference))
        );
        assert_eq!(actions(Choice::Remote), (vec![LinkAction::SetRole { role: Role::Remote }], None));
        assert_eq!(actions(Choice::Follow), (vec![LinkAction::SetRole { role: Role::Follow }], None));
        assert_eq!(actions(Choice::Detach), (vec![LinkAction::Detach], None));
        assert_eq!(actions(Choice::Attach), (vec![LinkAction::Attach], None));
    }
}
