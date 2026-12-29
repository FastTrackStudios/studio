//! The top bar's status icons at its right, old Signal's iPad top bar's
//! (`features/rigs/guitar/src/ui/tablet/topbar.rs` in the legacy tree: the
//! amber `PanicButton` glyph, then `Indicator { kind: "midi" }` and
//! `Indicator { kind: "audio" }`), each a press that says what's wrong, in
//! a panel drawn as the menus' (`menu::MenuPanel`'s frame and rows):
//!
//!   engine warning  the Panic glyph, amber while something's wrong: a rig
//!                   that failed to load, a block whose file isn't here, an
//!                   xrun in the last five seconds, input dropped; quiet ink
//!                   when all is well
//!   MIDI            green while the foot controller (the AIRSTEP) or a
//!                   keyboard is heard, red when a foot controller is
//!                   expected and isn't, amber when a rig with an
//!                   instrument has no keyboard; beside it the keyboard's
//!                   name ([`keys_line`])
//!   audio           green while the rig runs clean, amber for five seconds
//!                   after an xrun, red when no rig runs
//!   engine status   new here (old Signal had none): the mode, the link,
//!                   what it follows (SYNC LOST in amber when lost), and the
//!                   choice of what to follow, another system's playback or
//!                   Signal's own
//!
//! What's said is worked out by plain functions ([`engine_warnings`],
//! [`audio_notes`], [`midi_notes`], [`status_notes`]); the components only
//! draw them.

use dioxus::prelude::*;
use signal_widgets::PopupHost;

use super::menu::MENU_W;
use super::shell::Indicator;
use super::tokens::*;
use crate::adapter::{Health, Rig};
use crate::rig::Missing;
use signal_performance::KeyboardsHeard;

/// "Signal's own": following nothing, the rig's own playback.
pub const OWN: &str = "Signal's own";

/// What the app says of its engine and what it follows (the host's mode,
/// link and sources), for the Engine Status icon and the warning.
#[derive(Clone, PartialEq)]
pub struct EngineStatus {
    /// The mode's name ("Standalone") and what it does, in a line.
    pub mode: String,
    pub mode_words: String,
    /// The link, in words (empty: none), and whether it's lost.
    pub link: String,
    pub lost: bool,
    /// What's followed now, as a person reads it; none: Signal's own.
    pub source: Option<String>,
    /// What can be followed (the host's `sources()`), Signal's own among them.
    pub sources: Vec<String>,
    /// Why the last Load failed, if it did.
    pub failed: Option<String>,
    /// A source chosen (none: Signal's own); none: nothing to choose.
    pub on_follow: Option<EventHandler<Option<String>>>,
    /// The audio interface chosen here; none: not here.
    pub interfaces: Option<Interfaces>,
}

/// The audio interfaces the rig can play through, for the audio light.
#[derive(Clone, PartialEq)]
pub struct Interfaces {
    /// Those plugged in, each with whether it's the one: looked for as the
    /// panel opens.
    pub list: Callback<(), Vec<(String, bool)>>,
    pub on_pick: EventHandler<String>,
}

/// One line of a status panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Its label, small and spaced ("AUDIO"), or empty.
    pub label: String,
    pub words: String,
    /// Said in the warning amber.
    pub warn: bool,
}

fn note(label: &str, words: impl Into<String>, warn: bool) -> Note {
    Note {
        label: label.to_owned(),
        words: words.into(),
        warn,
    }
}

/// Whether the rig has struggled lately: an xrun under five seconds old.
fn struggling(health: &Health) -> bool {
    !health.ok()
}

/// What's wrong with the engine, each in a line: the rig that failed to
/// load, an xrun just now, input dropped. None: all is well.
#[must_use]
pub fn engine_warnings(failed: Option<&str>, missing: &[Missing], health: &Health) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(why) = failed {
        out.push(format!("The rig didn't load: {why}"));
    }
    out.extend(
        missing
            .iter()
            .map(|each| format!("{} plays without its file: {}", each.name, each.file)),
    );
    if struggling(health) {
        out.push(format!(
            "Audio dropped out just now ({} xruns since start)",
            health.xruns.unwrap_or(0)
        ));
    }
    if health.dropped > 0 {
        out.push(format!("{} blocks of input dropped", health.dropped));
    }
    out
}

/// The audio light's tone and what its press says: red with no rig
/// running (and why it `failed`), amber after an xrun, green when clean.
#[must_use]
pub fn audio_notes(running: bool, failed: Option<&str>, device: &str, health: &Health) -> (&'static str, Vec<Note>) {
    if !running {
        let why = failed.unwrap_or("No rig is running: press Load rig");
        return (VOID, vec![note("AUDIO", why, true)]);
    }
    let xruns = health.xruns.unwrap_or(0);
    let mut notes = vec![
        note("AUDIO", format!("Running on {device}"), false),
        note("ROUND TRIP", format!("{:.1} ms", health.round_trip_ms), false),
        note("XRUNS", format!("{xruns} since start"), struggling(health)),
    ];
    if health.dropped > 0 {
        notes.push(note("INPUT", format!("{} blocks dropped", health.dropped), true));
    }
    (pick(struggling(health), WARN, LIVE), notes)
}

/// What the bar says beside the MIDI light, for a rig that `plays` keys: the
/// keyboard it's played from (the one played last, of several); in amber,
/// that there's none, or that it was pulled out.
#[must_use]
pub fn keys_line(plays: bool, keyboards: Option<&KeyboardsHeard>) -> Option<Note> {
    let keys = keyboards.filter(|_| plays)?;
    if let Some(playing) = &keys.playing {
        if keys.heard().contains(&playing.as_str()) {
            return Some(note("KEYS", playing, false));
        }
        if keys.gone.contains(playing) {
            return Some(note("KEYS", format!("{playing} pulled out"), true));
        }
    }
    Some(match (keys.heard().as_slice(), keys.gone.last()) {
        ([], Some(gone)) => note("KEYS", format!("{gone} pulled out"), true),
        ([], None) if !keys.wanted.is_empty() => note("KEYS", format!("{} not found", keys.wanted), true),
        ([], None) => note("KEYS", "No keyboard", true),
        ([one], _) => note("KEYS", *one, false),
        (many, _) => note("KEYS", format!("{} MIDI inputs", many.len()), false),
    })
}

/// The MIDI light's tone and what its press says: the foot controller's
/// ([`foot_notes`]), then every keyboard pulled out, or that there's none;
/// those there are are in the panel's own rows.
#[must_use]
pub fn midi_notes(expected: bool, port: Option<&str>, plays: bool, keyboards: Option<&KeyboardsHeard>) -> (&'static str, Vec<Note>) {
    let (foot, mut notes) = foot_notes(expected, port);
    let line = keys_line(plays, keyboards);
    if let Some(keys) = keyboards {
        notes.extend(keys.gone.iter().map(|name| note("KEYS", format!("{name} was pulled out"), plays)));
        if keys.heard().is_empty() && keys.gone.is_empty() {
            notes.push(line.clone().unwrap_or_else(|| note("KEYS", "No keyboard", false)));
        }
    }
    let tone = match line {
        _ if foot == VOID => foot,
        Some(line) => pick(line.warn, WARN, LIVE),
        None => foot,
    };
    (tone, notes)
}

/// The foot controller's port when it's heard, red when one is expected and
/// isn't, quiet when none is.
fn foot_notes(expected: bool, port: Option<&str>) -> (&'static str, Vec<Note>) {
    match (expected, port) {
        (_, Some(port)) => (LIVE, vec![note("MIDI", format!("The foot controller is connected: {port}"), false)]),
        (true, None) => (VOID, vec![note("MIDI", "The foot controller (AIRSTEP) isn't connected", true)]),
        (false, None) => (INK_3, vec![note("MIDI", "No foot controller here", false)]),
    }
}

/// What the Engine Status panel says: the mode, the link, what's followed
/// (SYNC LOST in amber when the link is lost: never quiet).
#[must_use]
pub fn status_notes(status: &EngineStatus) -> Vec<Note> {
    let mut notes = vec![note("MODE", format!("{} · {}", status.mode, status.mode_words), false)];
    if status.lost {
        notes.push(note(
            "SYNC LOST",
            "Nothing heard from what it follows: playing on from the last word",
            true,
        ));
    }
    notes.push(note(
        "LINK",
        if status.link.is_empty() {
            "No link".to_owned()
        } else {
            status.link.clone()
        },
        status.lost,
    ));
    notes.push(note(
        "FOLLOWS",
        status.source.clone().unwrap_or_else(|| OWN.to_owned()),
        status.lost,
    ));
    notes
}

/// The panel's frame: the menus' (`MenuPanel`).
fn panel() -> String {
    format!(
        "width: {MENU_W}px; padding: 4px; box-sizing: border-box; background: {SHEET_2}; border: 1px solid {RULE_STRONG}; border-radius: {R_MD}; font-family: {FONT}; color: {INK};"
    )
}

/// What a status panel lets a person choose, under its notes.
#[derive(Clone, PartialEq)]
enum Choices {
    /// What to follow (Engine Status).
    Follow(EngineStatus),
    /// The interface to play through.
    PlayThrough {
        interfaces: Vec<(String, bool)>,
        on_pick: EventHandler<String>,
    },
    /// Which MIDI inputs the rig is played from.
    PlayFrom {
        health: Signal<Health>,
        on_pick: EventHandler<(String, bool)>,
    },
}

/// Open a status panel of `notes` and `choices` under the icon pressed at
/// `e`, its right edge at the icon's.
fn open_panel(host: Option<PopupHost>, e: &MouseEvent, title: &'static str, notes: Vec<Note>, choices: Option<Choices>) {
    let Some(host) = host else { return };
    let (c, el) = (e.client_coordinates(), e.element_coordinates());
    let (right, bottom) = (c.x - el.x + 44.0, c.y - el.y + 48.0);
    host.open(
        (right - MENU_W).max(8.0),
        bottom,
        MENU_W,
        move || {
            rsx! { StatusPanel { title, notes: notes.clone(), choices: choices.clone() } }
        },
        || {},
    );
}

#[component]
fn StatusPanel(title: &'static str, notes: Vec<Note>, choices: Option<Choices>) -> Element {
    rsx! {
        div { "data-signal-status-panel": "{title}", style: "{panel()}",
            Heading { words: title }
            for (i, n) in notes.iter().enumerate() {
                div { key: "{i}", "data-signal-status-note": "{n.label}", style: "display: flex; flex-direction: column; gap: 2px; padding: 8px 14px;",
                    if !n.label.is_empty() {
                        span { style: "font-size: 11px; font-weight: 750; letter-spacing: 0.1em; color: {pick(n.warn, WARN, INK_3)};", "{n.label}" }
                    }
                    span { style: "font-size: 15px; font-weight: 560; line-height: 1.35; color: {pick(n.warn, WARN, INK)};", "{n.words}" }
                }
            }
            match choices {
                Some(Choices::Follow(status)) => rsx! { FollowRows { status } },
                Some(Choices::PlayFrom { health, on_pick }) => rsx! { PlayFromRows { health, on_pick } },
                Some(Choices::PlayThrough { interfaces, on_pick }) => rsx! { PlayThroughRows { interfaces, on_pick } },
                None => rsx! {},
            }
        }
    }
}

#[component]
fn Heading(words: &'static str) -> Element {
    rsx! {
        div { style: "padding: 10px 14px 4px; font-size: 12px; font-weight: 700; letter-spacing: 0.1em; text-transform: uppercase; color: {INK_3};", "{words}" }
    }
}

/// What to follow, one of its sources; a press chooses and closes.
#[component]
fn FollowRows(status: EngineStatus) -> Element {
    let host = PopupHost::try_use();
    let on_follow = status.on_follow;
    rsx! {
        div { style: "height: 1px; margin: 4px 6px; background: {RULE};" }
        Heading { words: "Follow" }
        for source in status.sources.iter().cloned() {
            ChoiceRow {
                key: "{source}",
                kind: "follow",
                on: if source == OWN { status.source.is_none() } else { status.source.as_ref() == Some(&source) },
                name: source,
                on_press: move |source: String| {
                    if let Some(on_follow) = on_follow {
                        on_follow.call((source != OWN).then_some(source));
                    }
                    if let Some(host) = host {
                        spawn(async move { host.close() });
                    }
                },
            }
        }
    }
}

/// The interfaces, one of them played through; a press chooses and closes.
#[component]
fn PlayThroughRows(interfaces: Vec<(String, bool)>, on_pick: EventHandler<String>) -> Element {
    let host = PopupHost::try_use();
    rsx! {
        div { style: "height: 1px; margin: 4px 6px; background: {RULE};" }
        Heading { words: "Play through" }
        if interfaces.is_empty() {
            span { style: "display: block; padding: 8px 14px; font-size: 15px; font-weight: 560; color: {INK_2};", "No interface found" }
        }
        // Seven rows and a half: the half says there are more.
        div { style: "max-height: 360px; overflow-y: auto;",
            for (i, (name, on)) in interfaces.into_iter().enumerate() {
                ChoiceRow {
                    key: "{i}",
                    kind: "play-through",
                    name,
                    on,
                    on_press: move |name| {
                        on_pick.call(name);
                        if let Some(host) = host {
                            spawn(async move { host.close() });
                        }
                    },
                }
            }
        }
    }
}

/// Every MIDI input and whether the rig is played from it; a press switches
/// one and the panel stays, for the next.
#[component]
fn PlayFromRows(health: Signal<Health>, on_pick: EventHandler<(String, bool)>) -> Element {
    let ports = health.read().keyboards.as_ref().map(|keys| keys.ports.clone()).unwrap_or_default();
    if ports.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { style: "height: 1px; margin: 4px 6px; background: {RULE};" }
        Heading { words: "Play from" }
        // Seven rows and a half: the half says there are more.
        div { style: "max-height: 360px; overflow-y: auto;",
            for (i, (name, on)) in ports.into_iter().enumerate() {
                ChoiceRow { key: "{i}", kind: "play-from", name, on, on_press: move |name| on_pick.call((name, !on)) }
            }
        }
    }
}

/// One choice of a panel, a dot before those that are on.
#[component]
fn ChoiceRow(kind: &'static str, name: String, on: bool, on_press: EventHandler<String>) -> Element {
    let pressed = name.clone();
    rsx! {
        button {
            "data-signal-follow": (kind == "follow").then(|| name.clone()),
            "data-signal-play-from": (kind == "play-from").then(|| name.clone()),
            "data-signal-play-through": (kind == "play-through").then(|| name.clone()),
            "data-signal-choice-on": "{on}",
            "aria-pressed": "{on}",
            style: "display: flex; align-items: center; gap: 10px; width: 100%; min-height: 48px; padding: 0 14px; border: none; border-radius: {R}; text-align: left; font-size: 16px; font-weight: 560; font-family: {FONT}; cursor: pointer; background: {CLEAR}; color: {INK};",
            onclick: move |_| on_press.call(pressed.clone()),
            span { style: "width: 14px; display: flex; justify-content: center;",
                if on { span { style: "width: 8px; height: 8px; border-radius: 999px; background: {FOCUS_FG};" } }
            }
            span { style: "flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis;", "{name}" }
        }
    }
}

/// The engine warning: old Signal's Panic glyph (the amber "!" in its
/// octagon), amber while something's wrong ([`engine_warnings`]); a press
/// says what.
#[component]
pub fn EngineWarning(warnings: Vec<String>) -> Element {
    let host = PopupHost::try_use();
    let on = !warnings.is_empty();
    let ink = pick(on, "#fbbf24", INK_3);
    let says = if on { warnings.join("; ") } else { "The engine is well".to_owned() };
    rsx! {
        button {
            "aria-label": "Engine: {says}",
            title: "{says}",
            "data-signal-icon": "warning",
            "data-signal-icon-state": pick(on, "warn", "ok"),
            style: "align-self: stretch; min-width: 48px; flex-shrink: 0; padding: 0 12px; display: flex; align-items: center; justify-content: center; border: none; background: {CLEAR}; cursor: pointer;",
            onclick: move |e| {
                let notes = if warnings.is_empty() { vec![note("", "Nothing's wrong: the rig loaded and the audio runs clean", false)] } else { warnings.iter().map(|w| note("", w.clone(), true)).collect() };
                open_panel(host, &e, "Engine", notes, None);
            },
            svg { key: "{ink}", width: "16", height: "16", view_box: "0 0 16 16",
                path { d: "M5.2 1.5h5.6l3.7 3.7v5.6l-3.7 3.7H5.2l-3.7-3.7V5.2Z", fill: "none", stroke: ink, stroke_width: "1.5", stroke_linejoin: "round" }
                path { d: "M8 4.8v4", stroke: ink, stroke_width: "1.7", stroke_linecap: "round" }
                circle { cx: "8", cy: "11.2", r: "1", fill: ink }
            }
        }
    }
}

/// The MIDI light (old `Indicator { kind: "midi" }`) on the foot controller.
#[component]
pub fn MidiLight() -> Element {
    let rig = use_context::<Rig>();
    let host = PopupHost::try_use();
    let expected = rig.live.footswitch.is_some();
    let port = rig.live.footswitch.as_ref().and_then(|footswitch| footswitch.connected());
    let health = rig.health;
    let (tone, notes) = midi_notes(
        expected,
        port.as_deref(),
        rig.profile.read().plays_keys(),
        rig.health.read().keyboards.as_ref(),
    );
    let on_pick = use_callback(move |(port, on): (String, bool)| {
        if let Err(why) = rig.live.rig.play_from(&port, on) {
            rig.say(why.to_string());
        }
    });
    rsx! {
        span { "data-signal-icon": "midi", "data-signal-icon-state": "{tone_word(tone)}", style: "align-self: stretch; display: flex;",
            Indicator { kind: "midi", tone, onclick: move |e: MouseEvent| open_panel(host, &e, "MIDI", notes.clone(), Some(Choices::PlayFrom { health, on_pick })) }
        }
    }
}

/// The audio light (old `Indicator { kind: "audio" }`) on the rig's health;
/// its panel chooses the interface, where it's chosen here.
#[component]
pub fn AudioLight(#[props(default)] failed: Option<String>, #[props(default)] interfaces: Option<Interfaces>) -> Element {
    let rig = use_context::<Rig>();
    let host = PopupHost::try_use();
    let health = rig.health.read().clone();
    let (tone, notes) = audio_notes(rig.live.block > 0, failed.as_deref(), &rig.live.device, &health);
    rsx! {
        span { "data-signal-icon": "audio", "data-signal-icon-state": "{tone_word(tone)}", style: "align-self: stretch; display: flex;",
            Indicator { kind: "audio", tone, onclick: move |e: MouseEvent| {
                let choices = interfaces.as_ref().map(|here| Choices::PlayThrough { interfaces: here.list.call(()), on_pick: here.on_pick });
                open_panel(host, &e, "Audio", notes.clone(), choices);
            } }
        }
    }
}

/// Engine Status: what runs and what it follows, and the choice of what to
/// follow. Amber while the sync is lost.
#[component]
pub fn EngineStatusIcon(status: EngineStatus) -> Element {
    let host = PopupHost::try_use();
    let ink = if status.lost {
        WARN
    } else if status.source.is_some() {
        LIVE
    } else {
        INK_3
    };
    let says = status.source.clone().unwrap_or_else(|| OWN.to_owned());
    rsx! {
        button {
            "aria-label": "Engine status: following {says}",
            title: "Following {says}",
            "data-signal-icon": "engine",
            "data-signal-icon-state": if status.lost { "lost" } else if status.source.is_some() { "following" } else { "own" },
            style: "align-self: stretch; min-width: 44px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; border: none; background: transparent; cursor: pointer;",
            onclick: move |e| open_panel(host, &e, "Engine status", status_notes(&status), Some(Choices::Follow(status.clone()))),
            svg { key: "{ink}", width: "17", height: "17", view_box: "0 0 16 16",
                circle { cx: "8", cy: "8", r: "6.2", fill: "none", stroke: ink, stroke_width: "1.4" }
                path { d: "M5 9.5 7 7.5l1.6 1.6L11.5 6", fill: "none", stroke: ink, stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" }
            }
        }
    }
}

/// A tone, in a word for a script: ok, warn, down, off.
fn tone_word(tone: &str) -> &'static str {
    match tone {
        t if t == LIVE => "ok",
        t if t == WARN => "warn",
        t if t == VOID => "down",
        _ => "off",
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn clean() -> Health {
        Health {
            xruns: Some(0),
            round_trip_ms: 6.0,
            ..Health::default()
        }
    }

    #[test]
    fn the_warning_says_a_failed_load_a_missing_file_a_fresh_xrun_and_dropped_input() {
        assert!(engine_warnings(None, &[], &clean()).is_empty());
        let rough = Health {
            xruns: Some(3),
            last_xrun: Some(Instant::now()),
            dropped: 2,
            ..clean()
        };
        let amp = Missing {
            block: "amp".into(),
            name: "Deluxe (Clean)".into(),
            file: "clean.nam".into(),
            path: "/c/clean.nam".into(),
        };
        let said = engine_warnings(Some("no interface"), &[amp], &rough);
        assert_eq!(said.len(), 4, "{said:?}");
        assert!(said[0].contains("no interface"));
        assert_eq!(said[1], "Deluxe (Clean) plays without its file: clean.nam");
        assert!(said[2].contains("3 xruns"));
    }

    #[test]
    fn audio_is_red_with_no_rig_amber_after_an_xrun_green_when_clean() {
        assert_eq!(audio_notes(false, None, "", &clean()).0, VOID);
        let (_, notes) = audio_notes(false, Some("Stage Box isn't plugged in"), "", &clean());
        assert_eq!(notes[0].words, "Stage Box isn't plugged in");
        assert_eq!(audio_notes(true, None, "MiniFuse", &clean()).0, LIVE);
        let rough = Health {
            last_xrun: Some(Instant::now()),
            ..clean()
        };
        let (tone, notes) = audio_notes(true, None, "MiniFuse", &rough);
        assert_eq!(tone, WARN);
        assert!(notes.iter().any(|n| n.label == "XRUNS" && n.warn));
    }

    #[test]
    fn midi_is_the_foot_controller() {
        assert_eq!(midi_notes(true, Some("AIRSTEP"), false, None).0, LIVE);
        assert_eq!(midi_notes(true, None, false, None).0, VOID);
        assert_eq!(midi_notes(false, None, false, None).0, INK_3);
    }

    fn keys(heard: &[&str], gone: &[&str], wanted: &str) -> KeyboardsHeard {
        let named = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        KeyboardsHeard {
            ports: heard.iter().map(|&name| (name.to_owned(), true)).collect(),
            gone: named(gone),
            wanted: wanted.into(),
            playing: None,
        }
    }

    #[test]
    fn a_rig_with_an_instrument_says_its_keyboard_or_that_theres_none() {
        let said = |keys: KeyboardsHeard| keys_line(true, Some(&keys)).map(|line| (line.words, line.warn));
        assert_eq!(said(keys(&["Stage 88"], &[], "")), Some(("Stage 88".into(), false)));
        assert_eq!(said(keys(&["Stage 88", "Little"], &[], "")), Some(("2 MIDI inputs".into(), false)));
        let playing = |heard: &[&str], gone: &[&str]| KeyboardsHeard {
            playing: Some("Little".into()),
            ..keys(heard, gone, "")
        };
        assert_eq!(
            said(playing(&["Stage 88", "Little"], &[])),
            Some(("Little".into(), false)),
            "the one played"
        );
        assert_eq!(said(playing(&["Stage 88"], &["Little"])), Some(("Little pulled out".into(), true)));
        assert_eq!(said(keys(&[], &[], "")), Some(("No keyboard".into(), true)));
        assert_eq!(said(keys(&[], &["Stage 88"], "")), Some(("Stage 88 pulled out".into(), true)));
        assert_eq!(said(keys(&[], &[], "stage")), Some(("stage not found".into(), true)));
        assert_eq!(keys_line(false, Some(&keys(&[], &[], ""))), None, "a guitar rig needs none");
        assert_eq!(keys_line(true, None), None, "a track's keys are the session's");
    }

    #[test]
    fn the_midi_light_is_amber_without_a_keyboard_and_names_one_pulled_out() {
        let (tone, notes) = midi_notes(false, None, true, Some(&keys(&["Little"], &["Stage 88"], "")));
        assert_eq!(tone, LIVE, "still played from the other");
        assert!(notes.iter().any(|n| n.words.contains("Stage 88") && n.warn));
        assert_eq!(midi_notes(false, None, true, Some(&keys(&[], &[], ""))).0, WARN);
        assert_eq!(
            midi_notes(true, None, true, Some(&keys(&["Little"], &[], ""))).0,
            VOID,
            "the foot is missing"
        );
        let (tone, notes) = midi_notes(false, None, false, Some(&keys(&[], &[], "")));
        assert_eq!(tone, INK_3, "a guitar rig isn't warned");
        assert!(notes.iter().all(|n| !n.warn));
    }

    #[test]
    fn a_lost_sync_is_said_in_amber_never_quietly() {
        let status = EngineStatus {
            mode: "Remote device".into(),
            mode_words: "following Session".into(),
            link: "Link lost: playing on".into(),
            lost: true,
            source: Some("Studio @ voyager:47711".into()),
            sources: vec!["Studio @ voyager:47711".into(), OWN.into()],
            failed: None,
            on_follow: None,
            interfaces: None,
        };
        let notes = status_notes(&status);
        assert!(notes.iter().any(|n| n.label == "SYNC LOST" && n.warn));
        let fine = EngineStatus {
            lost: false,
            link: String::new(),
            source: None,
            ..status
        };
        let notes = status_notes(&fine);
        assert!(notes.iter().all(|n| !n.warn));
        assert!(notes.iter().any(|n| n.label == "FOLLOWS" && n.words == OWN));
    }
}

/// Program: while on and following another system, a patch pressed on the
/// screen is written into the section the show is in. Lit when on; not
/// following, it's off and can't be pressed, its title says why.
#[component]
pub fn ProgramToggle() -> Element {
    let rig = use_context::<Rig>();
    let mut program = rig.program;
    let ready = super::program_ready();
    let on = program() && ready.is_ok();
    let (ink, bg, edge) = match (&ready, on) {
        (Err(_), _) => (INK_3, CLEAR, RULE_STRONG),
        (Ok(()), true) => (ON_LIVE, LIVE, LIVE),
        (Ok(()), false) => (INK_2, CLEAR, RULE_STRONG),
    };
    let title = match &ready {
        Err(why) => (*why).to_owned(),
        Ok(()) if on => "Program on: a patch pressed goes into the section the show is in".to_owned(),
        Ok(()) => "Program: press, then a patch pressed goes into the section the show is in".to_owned(),
    };
    let state = match (&ready, on) {
        (Err(_), _) => "disabled",
        (Ok(()), true) => "on",
        (Ok(()), false) => "off",
    };
    rsx! {
        div { style: "align-self: stretch; display: flex; align-items: center; padding: 0 6px; flex-shrink: 0;",
            button {
                "data-signal-program": state,
                "aria-label": "{title}",
                title: "{title}",
                disabled: ready.is_err(),
                style: "height: 32px; padding: 0 12px; border-radius: 999px; border: 1.5px solid {edge}; background: {bg}; color: {ink}; font-family: {FONT}; font-size: 13px; font-weight: 750; white-space: nowrap; cursor: pointer; box-sizing: border-box;",
                onclick: move |_| {
                    if super::program_ready().is_ok() {
                        let next = !program();
                        program.set(next);
                    }
                },
                "Program"
            }
        }
    }
}
