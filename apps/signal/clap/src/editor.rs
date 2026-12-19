//! The plug-in's editor: Signal on the family's window (`app-frame`),
//! in the host's plug-in window.
//!
//! - **Rig**: the patches after the sampler, the one playing lit; a click
//!   plays one (with the rig's fade), as a live program change would.
//! - **Timeline**: what the host offers (`timeline-notes.draft/2` or `/1`,
//!   or nothing), its revision, the notes read, whether the plug-in claimed
//!   their playback.
//! - **Playback**: the schedule: legato transitions, shorts, the longest
//!   prefire (how early the earliest transition starts).
//!
//! It reads the plug-in's [`Status`] (atomics the audio thread and the
//! annotator write) every frame; it never locks what the audio thread uses.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use app_frame::frame::Frame;
use app_frame::look::Grounds;
use dioxus::prelude::*;
use nice_plug_dioxus::DioxusState;

/// The editor's size, logical pixels.
pub const SIZE: (u32, u32) = (720, 420);

/// What the editor shows, written where it happens.
#[derive(Default)]
pub struct Status {
    /// The patch file playing (its path).
    pub patch: Mutex<String>,
    /// The timeline-notes version the host offered: 0 none.
    pub version: AtomicU32,
    pub revision: AtomicU64,
    pub notes: AtomicU32,
    pub claimed: AtomicBool,
    pub legato: AtomicU32,
    pub shorts: AtomicU32,
    pub prefire_ms: AtomicU32,
    /// The rig's patches, in order.
    pub patches: Mutex<Vec<String>>,
    /// The one playing (the audio thread's word).
    pub playing: AtomicUsize,
    /// A patch the editor asked for: -1 none.
    pub asked: AtomicI64,
    /// The saved effect-tails setting (`on`, `off`, empty: the patch's),
    /// the plug-in's own persisted field, handed over when the editor opens.
    pub effect_tails: Mutex<Option<Arc<std::sync::RwLock<String>>>>,
}

impl Status {
    #[must_use]
    pub fn new() -> Status {
        Status {
            asked: AtomicI64::new(-1),
            ..Status::default()
        }
    }
}

/// The editor's window state (its size), kept with the plug-in's state.
#[must_use]
pub fn window() -> Arc<DioxusState> {
    DioxusState::new(|| SIZE)
}

fn row(label: &str, value: String) -> Element {
    rsx! {
        div { style: "display:flex; gap:12px; padding:3px 0; font-size:13px;",
            span { style: "width:150px; color:#8b8f99;", "{label}" }
            span { style: "color:#e6e7ea; font-variant-numeric:tabular-nums;", "{value}" }
        }
    }
}

fn section(title: &str, body: Element) -> Element {
    rsx! {
        div { style: "padding:12px 16px; border-bottom:1px solid #2a2c31;",
            div { style: "font-size:11px; letter-spacing:0.08em; text-transform:uppercase; color:#ff9f40; margin-bottom:6px;", "{title}" }
            {body}
        }
    }
}

/// The editor's root: no props; the plug-in's [`Status`] is in context.
#[component]
pub fn App() -> Element {
    let shared = use_context::<nice_plug_dioxus::SharedState>();
    let status = shared.get::<Status>().expect("the editor was opened with the plug-in's status");
    // Blitz redraws a document that changed: a tick each frame keeps the
    // figures live.
    let mut tick = use_signal(|| 0u64);
    tick += 1;
    let _ = *tick.read();

    let lock = |m: &Mutex<String>| m.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let patches = status.patches.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let playing = status.playing.load(Ordering::Relaxed);
    let version = match status.version.load(Ordering::Relaxed) {
        0 => "none: everything plays live".to_owned(),
        v => format!("timeline-notes.draft/{v}"),
    };
    let claimed = if status.claimed.load(Ordering::Relaxed) {
        "claimed: live input apart"
    } else {
        "not claimed"
    };
    let pills = patches.iter().enumerate().map(|(i, name)| {
        let lit = i == playing;
        let style = format!(
            "padding:6px 12px; border-radius:14px; cursor:pointer; font-size:13px; background:{}; color:{}; border:1px solid {};",
            if lit { "#ff9f40" } else { "#1d1e22" },
            if lit { "#141518" } else { "#e6e7ea" },
            if lit { "#ff9f40" } else { "#2a2c31" },
        );
        let asked = Arc::clone(&status);
        rsx! {
            div { key: "{i}", style, onclick: move |_| asked.asked.store(i as i64, Ordering::Relaxed), "{name}" }
        }
    });
    let rig = if patches.is_empty() {
        rsx! { div { style: "font-size:13px; color:#8b8f99;", "No rig: the sampler alone (a patch file's `rig`)." } }
    } else {
        rsx! { div { style: "display:flex; flex-wrap:wrap; gap:8px;", {pills} } }
    };
    // The frame fills its parent (`height: 100%`, its content `flex: 1 1 0`
    // under `overflow: hidden`); a plug-in window's document gives the
    // root no height, so without this the whole editor lays out zero
    // pixels tall and the window shows nothing.
    rsx! {
        div { style: "position:fixed; inset:0; width:100vw; height:100vh; display:flex; flex-direction:column;",
            Frame { title: "Signal".to_owned(), grounds: Grounds::SESSION, phone: true,
                div { style: "flex:1; overflow:auto; background:#141518; color:#e6e7ea; font-family:sans-serif;",
                    {section("Patch", row("plays", lock(&status.patch)))}
                    {section("Rig", rig)}
                    {section("Timeline", rsx! {
                        {row("host offers", version)}
                        {row("revision", status.revision.load(Ordering::Relaxed).to_string())}
                        {row("notes read", status.notes.load(Ordering::Relaxed).to_string())}
                        {row("playback", claimed.to_owned())}
                    })}
                    {section("Effects at a start", tails_toggle(&status))}
                    {section("Playback version", rsx! {
                        {row("legato transitions", status.legato.load(Ordering::Relaxed).to_string())}
                        {row("shorts", status.shorts.load(Ordering::Relaxed).to_string())}
                        {row("earliest start", format!("{} ms before its note", status.prefire_ms.load(Ordering::Relaxed)))}
                    })}
                }
            }
        }
    }
}

/// The effect-tails setting: on, the rig's delays and reverbs start
/// ringing at a start inside their tails; off, they start empty. A click
/// flips it; it's saved with the plug-in's state.
fn tails_toggle(status: &Arc<Status>) -> Element {
    let saved = status.effect_tails.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let word = saved
        .as_ref()
        .map(|s| s.read().unwrap_or_else(PoisonError::into_inner).clone())
        .unwrap_or_default();
    let on = crate::replay::EffectTails::parse(&word) != Some(crate::replay::EffectTails::Off);
    let label = if on {
        "Delays and reverbs ring on at a start: on"
    } else {
        "Delays and reverbs ring on at a start: off"
    };
    let style = format!(
        "display:inline-block; padding:6px 12px; border-radius:14px; cursor:pointer; font-size:13px; background:{}; color:{};",
        if on { "#ff9f40" } else { "#1d1e22" },
        if on { "#141518" } else { "#e6e7ea" },
    );
    rsx! {
        div { style, onclick: move |_| {
                if let Some(saved) = &saved {
                    *saved.write().unwrap_or_else(PoisonError::into_inner) = if on { "off" } else { "on" }.to_owned();
                }
            },
            "{label}"
        }
    }
}
