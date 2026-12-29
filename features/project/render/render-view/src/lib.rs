//! The Render window, as REAPER's: its setup (what's heard, over what, the
//! format, the level, the name), then the render as it goes and after: the
//! format line, a progress bar with the time taken and how many times
//! realtime, the master's meter with its peak hold and clip, the waveform
//! drawn as it's made (what clips red), a table of every file (File,
//! Length, Peak, Clips, max LUFS-M, max LUFS-S, LUFS-I, LRA) whose rows
//! pick the file shown, each file's charts (its peaks, momentary and
//! short-term loudness over time, the integrated loudness and its range,
//! its regions and markers, a readout under the pointer), and what to do
//! when it's done.
//!
//! Every press is an [`Ask`] given to whoever hosts the window: it starts
//! and stops renders, launches and shows files. What's drawn is
//! [`geometry`]'s, from the report alone.

mod bounce;
pub mod geometry;
pub mod setup;

use std::path::PathBuf;

use dioxus::prelude::*;
use render::{BounceReport, BounceRequest, FileReport, LeftOut, Phase, RenderReport, RenderRequest};
use track::TrackId;

use crate::bounce::BounceStatus;
use crate::geometry::{hold_text, loudness_line, loudness_y, meter_at, meter_marks, readout, silent_end, waveform};
use crate::setup::{ALWAYS_WHOLE, HEARD, Heard, LEVELS, OVER, Over, SAMPLES, SONGS, Setup, Songs, TAIL};

/// What a press in the window asks of its host.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Album,
    /// Render this.
    Render(RenderRequest),
    /// Bounce this: a mix and its buses, or a whole set.
    Bounce(BounceRequest),
    /// Choose the folder the files go in, starting at the one in the form.
    ChooseFolder {
        from: String,
        chosen: EventHandler<PathBuf>,
    },
    /// Stop the render under way.
    Cancel,
    /// Let go of every solo: the master is the whole mix again.
    ClearSolo,
    /// Show file `n`.
    Select(usize),
    /// Back to the setup.
    Back,
    /// Close the window.
    Close,
    /// Open the shown file in the system's player.
    Launch,
    /// Show the files' folder.
    OpenFolder,
    /// Show the files in the app's media browser.
    MediaExplorer,
    /// Write the statistics as a page beside the files, and open it.
    ExportPage,
    /// Open a render from before, kept where this says (`saved`).
    Open(String),
    /// When a render finishes: close the window.
    CloseWhenDone(bool),
    /// When a render finishes: back to the setup.
    BackWhenDone(bool),
}

/// Why the last press on Render made nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub why: String,
    /// Whether another folder is what's needed: its drive isn't connected.
    pub elsewhere: bool,
}

/// Which page the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Album,
    Setup,
    Status,
    /// A bounce as it goes, and after.
    Bounce,
}

const INK: &str = "#e4e4e7";
const FAINT: &str = "#a1a1aa";
const GROUND: &str = "#18181b";
const PANEL: &str = "#111113";
const RIM: &str = "#2e2e33";
const ACCENT: &str = "#3b82f6";
const CLIP: &str = "#e02424";
const SOLO: &str = "#facc15";
const WARNING: &str = "#ffc181";

/// The window: the setup, or the render as it goes (`report`, file
/// `selected` shown). The form starts as `defaults` and stays as it's left
/// until the window closes. `tracks` are a stem render's; `past` the renders
/// from before the setup offers to open; `soloed` the names of what's
/// soloed now, all a master render has; `without` the effects an export
/// would miss as things are; `refused` why the last press on
/// Render made nothing; `close_when_done` and `back_when_done` its two
/// checkboxes.
#[component]
pub fn RenderWindow(
    masters: Option<Element>,
    #[props(default)] defaults: Setup,
    page: Page,
    report: Option<RenderReport>,
    /// The bounce it follows.
    #[props(default)]
    bounce: Option<BounceReport>,
    /// Whether a set is being played, whose every song can be bounced.
    #[props(default)]
    in_a_set: bool,
    #[props(default)] past: Vec<RenderReport>,
    selected: usize,
    tracks: Vec<TrackId>,
    #[props(default)] soloed: Vec<String>,
    #[props(default)] without: LeftOut,
    #[props(default)] refused: Option<Refused>,
    /// Whether a folder can be chosen here ([`Ask::ChooseFolder`]).
    #[props(default)]
    browses: bool,
    close_when_done: bool,
    back_when_done: bool,
    on: EventHandler<Ask>,
) -> Element {
    // Kept while a render is shown: Back finds the form as it was left.
    let setup = use_signal(|| defaults);
    rsx! {
        div {
            "data-render-window": "",
            style: "display:flex; flex-direction:column; gap:10px; width:100%; height:100%; padding:14px 16px; box-sizing:border-box; background:{GROUND}; color:{INK}; font-size:13px; font-family:system-ui, sans-serif; overflow:hidden;",
            // The window is modal: its keys are its own (a file's name typed
            // here never plays, loops or opens the Browser behind it).
            onkeydown: move |event: KeyboardEvent| {
                event.stop_propagation();
                if let Some(ask) = key_ask(&event.key()) {
                    on.call(ask);
                }
            },
            onkeyup: move |event: KeyboardEvent| event.stop_propagation(),
            match (page, report) {
                (Page::Bounce, _) if bounce.is_some() => rsx! { BounceStatus { report: bounce.unwrap_or_default(), on } },
                (Page::Status, Some(report)) => rsx! { Status { report, selected, close_when_done, back_when_done, on } },
                _ => rsx! { SetupPage { masters, setup, tracks, soloed, without, refused, browses, in_a_set, past, on } },
            }
        }
    }
}

/// What a key pressed in the window asks: Escape closes it; every other
/// key is the focused field's, or nothing.
#[must_use]
pub fn key_ask(key: &Key) -> Option<Ask> {
    matches!(key, Key::Named(NamedKey::Escape)).then_some(Ask::Close)
}

/// A row of choices, the chosen one lit.
fn choices<T: Copy + PartialEq + 'static>(label: &str, options: &[(T, &str)], now: T, pick: impl FnMut(T) + Clone + 'static) -> Element {
    rsx! {
        div { style: "display:flex; align-items:center; gap:8px;",
            span { style: "width:96px; color:{FAINT};", "{label}" }
            div { style: "display:flex; gap:4px; flex-wrap:wrap;",
                for (value, name) in options.iter().copied() {
                    {
                        let mut pick = pick.clone();
                        let lit = value == now;
                        let ground = if lit { ACCENT } else { PANEL };
                        rsx! {
                            div {
                                key: "{name}",
                                "data-choice": "{name}",
                                "data-lit": "{lit}",
                                role: "radio",
                                aria_checked: "{lit}",
                                style: "padding:4px 10px; border-radius:6px; cursor:pointer; border:1px solid {RIM}; background:{ground};",
                                onclick: move |_| pick(value),
                                "{name}"
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The setup: what's rendered and how, then Render.
#[component]
fn SetupPage(
    masters: Option<Element>,
    mut setup: Signal<Setup>,
    tracks: Vec<TrackId>,
    soloed: Vec<String>,
    without: LeftOut,
    refused: Option<Refused>,
    browses: bool,
    in_a_set: bool,
    past: Vec<RenderReport>,
    on: EventHandler<Ask>,
) -> Element {
    let chosen = use_callback(move |folder: PathBuf| setup.write().folder = folder.display().to_string());
    let choose_folder = move || {
        let from = setup.peek().folder.clone();
        on.call(Ask::ChooseFolder { from, chosen });
    };
    let now = setup();
    let rates: [(u32, &str); 4] = [(44_100, "44.1 kHz"), (48_000, "48 kHz"), (88_200, "88.2 kHz"), (96_000, "96 kHz")];
    let bounce_rates: Vec<(Option<u32>, &str)> = std::iter::once((None, "Project"))
        .chain(rates.iter().map(|(rate, name)| (Some(*rate), *name)))
        .collect();
    let channels: [(bool, &str); 2] = [(false, "Stereo"), (true, "Mono")];
    let request = now.request(&tracks);
    let bounce = now.bounce();
    let bouncing = bounce.is_some();
    let seconds = !bouncing && now.over == Over::Seconds;
    // A set's songs share no tracks: each its own buses.
    let heard: &[(Heard, &str)] = if now.songs == Songs::Set { &HEARD[..2] } else { &HEARD };
    let without = match now.heard {
        _ if bouncing => &without.whole_mix,
        Heard::Stems => &without.stems,
        Heard::Alone => &without.alone,
        Heard::Master | Heard::MixAndBuses => &without.mix,
    };
    let go = match bounce {
        Some(bounce) => Ask::Bounce(bounce),
        None => Ask::Render(request.clone()),
    };
    rsx! {
        div { style: "display:flex;align-items:center;justify-content:space-between;font-size:16px;font-weight:600;", "Render"
            div { style:"display:flex;gap:10px;align-items:center;",
                {masters}
                button { onclick:move |_|on.call(Ask::Album), "Album…" }
            }
        }
        div { style: "display:flex; flex-direction:column; gap:8px; padding:12px; border:1px solid {RIM}; border-radius:8px; background:{PANEL};",
            if in_a_set {
                {choices("Songs", &SONGS, now.songs, move |songs| {
                    let mut setup = setup.write();
                    setup.songs = songs;
                    if songs == Songs::Set && matches!(setup.heard, Heard::Stems | Heard::Alone) {
                        setup.heard = Heard::MixAndBuses;
                    }
                })}
            }
            {choices("Source", heard, now.heard, move |heard| setup.write().heard = heard)}
            if !bouncing && now.heard == Heard::Master && !soloed.is_empty() {
                div { "data-render-soloed": "{soloed.len()}", style: "display:flex; align-items:center; gap:8px;",
                    span { style: "width:96px;" }
                    span { style: "min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; padding:4px 10px; border-radius:6px; background:{SOLO}; color:#1c1917; font-weight:600;", {solo_line(&soloed)} }
                    {button("Whole mix", "clear-solo", false, move |_| on.call(Ask::ClearSolo))}
                }
            }
            if !without.is_empty() {
                div { "data-render-without": "{without.len()}", style: "display:flex; gap:8px; color:{WARNING};",
                    span { style: "flex:none; width:96px;" }
                    div { style: "min-width:0; max-height:76px; overflow-y:auto;",
                        for said in without { div { "{said}" } }
                    }
                }
            }
            if bouncing {
                div { "data-render-bounds": "whole", style: "display:flex; align-items:center; gap:8px;",
                    span { style: "width:96px; color:{FAINT};", "Bounds" }
                    span { {ALWAYS_WHOLE} }
                }
            } else {
                {choices("Bounds", &OVER, now.over, move |over| setup.write().over = over)}
            }
            if seconds {
                // Not "number": the window's renderer draws no text in one.
                div { style: "display:flex; gap:8px; align-items:center; padding-left:104px;",
                    label { "Start (s) "
                        input { r#type: "text", inputmode: "decimal", "data-render-start": "", value: "{now.start}",
                            style: "width:108px; padding:4px; background:{GROUND}; color:{INK}; border:1px solid {RIM};",
                            oninput: move |event| setup.write().start = event.value() }
                    }
                    label { "End (s) "
                        input { r#type: "text", inputmode: "decimal", "data-render-end": "", value: "{now.end}",
                            style: "width:108px; padding:4px; background:{GROUND}; color:{INK}; border:1px solid {RIM};",
                            oninput: move |event| setup.write().end = event.value() }
                    }
                }
            }
            if bouncing {
                {choices("Tail", &TAIL, now.tail, move |tail| setup.write().tail = tail)}
            }
            if !bouncing {
                {choices("Format",&[(false,"WAV"),(true,"AIFF")],now.aiff,move |aiff|{
                    let mut s=setup.write();
                    s.aiff=aiff;
                    if aiff && s.sample==render::Sample::Float32{s.sample=render::Sample::Int24;}
                })}
            }
            {choices("Depth",if !bouncing && now.aiff{&SAMPLES[..3]}else{&SAMPLES},now.sample, move |sample|setup.write().sample=sample)}
            if bouncing {
                {choices("Rate", &bounce_rates, now.bounce_rate, move |rate| setup.write().bounce_rate = rate)}
            } else {
                {choices("Rate", &rates, now.rate, move |rate| setup.write().rate = rate)}
                {choices("Channels", &channels, now.mono, move |mono| setup.write().mono = mono)}
                if now.sample!=render::Sample::Float32 {
                    {choices("Dither", &[(false,"Off"),(true,"Triangular")], now.dither,move |dither|setup.write().dither=dither)}
                }
                {choices("Level", &LEVELS, now.level, move |level| setup.write().level = level)}
                div { style: "display:flex; align-items:center; gap:8px;",
                    span { style: "width:96px; color:{FAINT};", "File name" }
                    input {
                        "data-render-name": "",
                        value: "{now.pattern}",
                        style: "flex:1; padding:4px 8px; background:{GROUND}; color:{INK}; border:1px solid {RIM}; border-radius:6px;",
                        oninput: move |event| setup.write().pattern = event.value(),
                    }
                }
            }
            div { style: "display:flex; align-items:center; gap:8px;",
                span { style: "width:96px; color:{FAINT};", "Folder" }
                input {
                    "data-render-folder": "{now.folder}",
                    value: "{now.folder}",
                    title: "In the song's folder, or a whole path",
                    style: "flex:1; min-width:0; padding:4px 8px; background:{GROUND}; color:{INK}; border:1px solid {RIM}; border-radius:6px;",
                    oninput: move |event| setup.write().folder = event.value(),
                }
                if browses {
                    {button("Choose…", "folder", false, move |_| choose_folder())}
                }
            }
            if !bouncing {
                div { style: "color:{FAINT};", "{render::format_line(request.format)} · $project, $track, $tracknumber, $region name the files" }
            }
        }
        if past.iter().any(|report| report.saved.is_some()) {
            div { style: "display:flex; flex-direction:column; gap:2px; padding:10px 12px; border:1px solid {RIM}; border-radius:8px; background:{PANEL}; overflow:auto; min-height:0;",
                span { style: "color:{FAINT}; margin-bottom:4px;", "Past renders" }
                for (n, report) in past.into_iter().filter(|report| report.saved.is_some()).take(8).enumerate() {
                    {
                        let saved = report.saved.clone().unwrap_or_default();
                        let said = past_line(&report);
                        rsx! {
                            div {
                                key: "{saved}",
                                "data-render-past": "{n}",
                                role: "button",
                                aria_label: "{said}",
                                style: "padding:4px 8px; border-radius:6px; cursor:pointer;",
                                onclick: move |_| on.call(Ask::Open(saved.clone())),
                                "{said}"
                            }
                        }
                    }
                }
            }
        }
        div { style: "flex:1;" }
        div { style: "display:flex; justify-content:flex-end; align-items:center; gap:8px;",
            if let Some(Refused { why, elsewhere }) = refused {
                {
                    let why = sentence(&why);
                    rsx! { span { "data-render-refused": "{why}", role: "alert", style: "flex:1; min-width:0; text-align:right; color:{WARNING};", "{why}" } }
                }
                if elsewhere && browses {
                    {button("Choose folder…", "elsewhere", false, move |_| choose_folder())}
                }
            }
            {button("Close", "close", false, move |_| on.call(Ask::Close))}
            button {
                "data-render-button": "render",
                disabled: seconds && now.span().is_none(),
                style: "padding:6px 14px; border-radius:6px; border:1px solid {RIM}; background:{ACCENT}; color:{INK}; cursor:pointer;",
                onclick: move |_| on.call(go.clone()), "Render"
            }
        }
    }
}

/// A refusal as a sentence of its own: its first letter a capital.
fn sentence(why: &str) -> String {
    let mut letters = why.chars();
    letters
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// What's soloed in a line: "Solo: Kick, Snare and 3 more".
#[must_use]
pub fn solo_line(soloed: &[String]) -> String {
    let named = soloed.iter().take(2).map(String::as_str).collect::<Vec<_>>().join(", ");
    match soloed.len().saturating_sub(2) {
        0 => format!("Solo: {named}"),
        more => format!("Solo: {named} and {more} more"),
    }
}

/// A past render in a line: its first file, how many more, its loudness,
/// and its folder where that isn't in the song's.
#[must_use]
pub fn past_line(report: &RenderReport) -> String {
    let first = report.files.first().map(render_page::row);
    let name = first.as_ref().map_or_else(String::new, |row| row.file.clone());
    let more = match report.files.len() {
        0 | 1 => String::new(),
        n => format!(" and {} more", n - 1),
    };
    let loudness = first
        .filter(|row| row.integrated != "–")
        .map_or_else(String::new, |row| format!(" · {} LUFS-I, peak {}", row.integrated, row.peak));
    let place = report
        .files
        .first()
        .filter(|file| render::is_whole(&file.path))
        .and_then(|file| file.path.rsplit_once(['/', '\\']))
        .map_or_else(String::new, |(folder, _)| format!(" · in {folder}"));
    format!("{name}{more}{loudness} · {}{place}", report.format)
}

/// A button, `main` the one lit.
fn button(label: &str, mark: &str, main: bool, onclick: impl FnMut(MouseEvent) + 'static) -> Element {
    let ground = if main { ACCENT } else { PANEL };
    rsx! {
        div {
            "data-render-button": "{mark}",
            role: "button",
            style: "padding:6px 14px; border-radius:6px; border:1px solid {RIM}; background:{ground}; cursor:pointer; white-space:nowrap;",
            onclick,
            "{label}"
        }
    }
}

/// A checkbox and its label.
fn checkbox(label: &str, mark: &str, on: bool, onclick: impl FnMut(MouseEvent) + 'static) -> Element {
    let tick = if on { "✓" } else { "" };
    rsx! {
        div {
            "data-render-check": "{mark}",
            "data-on": "{on}",
            role: "checkbox",
            aria_checked: "{on}",
            aria_label: "{label}",
            style: "display:flex; align-items:center; gap:6px; cursor:pointer;",
            onclick,
            div { style: "width:14px; height:14px; border:1px solid {FAINT}; border-radius:3px; display:flex; align-items:center; justify-content:center; font-size:11px;", "{tick}" }
            span { "{label}" }
        }
    }
}

/// Seconds as `m:ss`.
fn minutes(seconds: f64) -> String {
    let seconds = seconds.round() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// What is said of a whole song's file of `length_s` that is silent for its
/// last `silent_s`.
#[component]
fn LateEnd(length_s: f64, silent_s: f64) -> Element {
    let (from, silent) = (minutes(length_s - silent_s), minutes(silent_s));
    rsx! {
        div { "data-render-silent-end": "{silent}", style: "color:#ffc181;",
            "Nothing sounds after {from}: {silent} of silence at the end. A marker named {render::END_MARKER} says where the song ends."
        }
    }
}

/// The render as it goes, and after.
#[component]
fn Status(report: RenderReport, selected: usize, close_when_done: bool, back_when_done: bool, on: EventHandler<Ask>) -> Element {
    let mut charts = use_signal(|| false);
    let running = report.phase.running();
    // While it renders, the file being rendered; after, the one picked.
    let shown = match report.phase {
        Phase::Running { file } => file,
        _ => selected.min(report.files.len().saturating_sub(1)),
    };
    let file = report.files.get(shown).cloned();
    let progress = (report.progress.clamp(0.0, 1.0) * 100.0) as f32;
    let status = report.status();
    let done = matches!(report.phase, Phase::Finished);
    // Of the whole song at the master: a stem is silent where it doesn't play.
    let whole = matches!(
        (&report.request.request.source, report.request.request.range),
        (render::Source::Master, render::Range::WholeSong)
    );
    let late_end = file
        .as_ref()
        .filter(|_| done && whole)
        .and_then(|file| silent_end(file).map(|silent| (file.length_s, silent)));
    rsx! {
        div { style: "text-align:center; color:{FAINT};", "data-render-format": "", "{report.format}" }
        div { style: "display:flex; flex-direction:column; gap:6px;",
            span { style: "font-weight:600;", "Render status" }
            div { "data-render-progress": "{progress:.0}", style: "height:10px; border-radius:5px; background:{PANEL}; border:1px solid {RIM}; overflow:hidden;",
                div { style: "height:100%; width:{progress}%; background:{ACCENT};" }
            }
            div { "data-render-status": "{status}", style: "text-align:center;", "{status}" }
        }
        MasterMeter { meter: report.meter.clone() }
        if let Some(selected)=file.as_ref(){
            for loss in &selected.losses {div {style:"color:#ffc181;","{loss}"}}
        }
        if let Some((length_s, silent_s)) = late_end {
            LateEnd { length_s, silent_s }
        }
        if !running && report.files.len() > 1 {
            {
                let count = report.files.len();
                let name = file.as_ref().map(|file| render_page::row(file).file).unwrap_or_default();
                rsx! {
                    div { "data-render-stepper": "{shown}", style: "display:flex; align-items:center; gap:8px;",
                        span { style: "color:{FAINT};", "File {shown + 1} of {count}:" }
                        span { style: "flex:1; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{name}" }
                        {button("‹ Previous", "previous", false, move |_| on.call(Ask::Select(step(shown, count, -1))))}
                        {button("Next ›", "next", false, move |_| on.call(Ask::Select(step(shown, count, 1))))}
                    }
                }
            }
        }
        if charts() {
            if let Some(file) = file.clone() { Charts { file } }
        } else if let Some(file) = file.clone() {
            Waveform { file }
        }
        FileTable { report: report.clone(), shown, running, on }
        div { style: "display:flex; align-items:center; gap:18px;",
            span { style: "color:{FAINT};", "When finished:" }
            {checkbox("Close render windows", "close-when-done", close_when_done, move |_| on.call(Ask::CloseWhenDone(!close_when_done)))}
            {checkbox("Return to render setup", "back-when-done", back_when_done, move |_| on.call(Ask::BackWhenDone(!back_when_done)))}
            div { style: "flex:1;" }
            {button(if charts() { "Waveform" } else { "Stats/Charts" }, "charts", false, move |_| charts.toggle())}
        }
        div { style: "display:flex; gap:8px; align-items:center;",
            if done {
                {button("Launch file", "launch", false, move |_| on.call(Ask::Launch))}
                {button("Open folder…", "open-folder", false, move |_| on.call(Ask::OpenFolder))}
                {button("Media Explorer…", "media-explorer", false, move |_| on.call(Ask::MediaExplorer))}
                {button("Export page", "export", false, move |_| on.call(Ask::ExportPage))}
            }
            div { style: "flex:1;" }
            if running {
                {button("Cancel", "cancel", false, move |_| on.call(Ask::Cancel))}
            } else {
                {button("Back", "back", false, move |_| on.call(Ask::Back))}
                {button("Close", "close", true, move |_| on.call(Ask::Close))}
            }
        }
    }
}

/// The master's meter: each channel's level, its highest held (the
/// readout at the right, red once anything clipped), on a dB scale.
#[component]
fn MasterMeter(meter: render::Meter) -> Element {
    let hold = meter.hold_db.iter().copied().fold(render::SILENCE, f64::max);
    let readout = hold_text(hold);
    let readout_ground = if meter.clipped { CLIP } else { PANEL };
    let floor = meter_at(0.0) * 100.0;
    rsx! {
        div { "data-render-meter": "", "data-clipped": "{meter.clipped}", style: "display:flex; align-items:center; gap:8px;",
            span { style: "width:80px; text-align:right; color:{FAINT};", "Master mix" }
            div { style: "flex:1; display:flex; flex-direction:column; gap:2px; position:relative;",
                for (n, level) in meter.level_db.iter().enumerate() {
                    {
                        let width = meter_at(*level) * 100.0;
                        let held = meter_at(meter.hold_db.get(n).copied().unwrap_or(render::SILENCE)) * 100.0;
                        rsx! {
                            div { key: "{n}", style: "height:9px; position:relative; background:#0b3d2e;",
                                div { style: "position:absolute; left:0; top:0; bottom:0; width:{width}%; background:linear-gradient(90deg, #1f9d6b 0%, #2ec27e 75%, #e5c33a 92%, {CLIP} 100%);" }
                                div { style: "position:absolute; top:0; bottom:0; left:{held}%; width:2px; background:{INK};" }
                                div { style: "position:absolute; top:0; bottom:0; left:{floor}%; right:0; background:rgba(224,36,36,0.25);" }
                            }
                        }
                    }
                }
                div { style: "position:relative; height:12px; font-size:9px; color:{FAINT};",
                    for (at, label) in meter_marks() {
                        span { key: "{label}", style: "position:absolute; left:{at * 100.0}%; transform:translateX(-50%);", "{label}" }
                    }
                }
            }
            div { "data-render-hold": "{readout}", style: "width:48px; text-align:center; padding:2px 0; border-radius:4px; background:{readout_ground};", "{readout}" }
        }
    }
}

/// A file's waveform, a lane a channel, what clips red; drawn as far as
/// it's rendered.
#[component]
fn Waveform(file: FileReport) -> Element {
    let channels = file.series.peaks.first().map_or(2, Vec::len).max(1);
    let lane = 150.0 / channels as f64;
    let lanes: Vec<(f64, String, String)> = (0..channels)
        .map(|channel| {
            let (plain, clipped) = waveform(&file, channel, 1000.0, lane);
            (channel as f64 * lane, plain, clipped)
        })
        .collect();
    rsx! {
        div { "data-render-waveform": "{file.path}", style: "height:150px; background:#0a0a0b; border:1px solid {RIM}; border-radius:6px; overflow:hidden;",
            svg { width: "100%", height: "150", view_box: "0 0 1000 150", preserve_aspect_ratio: "none",
                for (top, plain, clipped) in lanes {
                    g { key: "{top}", transform: "translate(0 {top})",
                        line { x1: "0", y1: "{lane / 2.0}", x2: "1000", y2: "{lane / 2.0}", stroke: "#333", stroke_width: "1" }
                        path { d: "{plain}", fill: "#cfd2d6" }
                        path { d: "{clipped}", fill: CLIP }
                    }
                }
            }
        }
    }
}

/// A file's charts: its peaks, its momentary and short-term loudness over
/// time, its integrated loudness and range, its regions and markers (each
/// shown or hidden), and a readout under the pointer.
#[component]
fn Charts(file: FileReport) -> Element {
    let mut show_regions = use_signal(|| true);
    let mut show_markers = use_signal(|| true);
    let mut hover = use_signal(|| None::<f64>);
    let mut width = use_signal(|| 1000.0_f64);
    let (w, wave_h, loud_h) = (1000.0, 60.0, 180.0);
    let (plain, clipped) = waveform(&file, 0, w, wave_h);
    let momentary = loudness_line(&file, &file.series.momentary, w, loud_h);
    let short_term = loudness_line(&file, &file.series.short_term, w, loud_h);
    let stats = file.stats.clone();
    let band = stats.as_ref().map(|stats| {
        (
            loudness_y(stats.range_low_lufs + stats.range_lu, loud_h),
            loudness_y(stats.range_low_lufs, loud_h),
        )
    });
    let integrated = stats.as_ref().map(|stats| loudness_y(stats.integrated_lufs, loud_h));
    let x_of = |s: f64| if file.length_s > 0.0 { s / file.length_s * w } else { 0.0 };
    let regions: Vec<(f64, f64, String)> = if show_regions() {
        file.marks
            .iter()
            .filter_map(|mark| Some((x_of(mark.at_s), x_of(mark.end_s?), mark.name.clone())))
            .collect()
    } else {
        Vec::new()
    };
    let markers: Vec<(f64, String)> = if show_markers() {
        file.marks
            .iter()
            .filter(|mark| mark.end_s.is_none())
            .map(|mark| (x_of(mark.at_s), mark.name.clone()))
            .collect()
    } else {
        Vec::new()
    };
    let grid: Vec<(f64, i32)> = (0..=10)
        .map(|n| -6 * n)
        .map(|lufs| (loudness_y(f64::from(lufs), loud_h), lufs))
        .collect();
    let said = hover().and_then(|x| readout(&file, x / width() * w, w));
    let hover_x = hover().map(|x| x / width() * w);
    let legend = stats.as_ref().map_or_else(String::new, |stats| {
        format!("LUFS-I {}  LRA {:.1}", render_page::lufs(stats.integrated_lufs), stats.range_lu)
    });
    rsx! {
        div { "data-render-charts": "{file.path}", style: "display:flex; flex-direction:column; gap:4px;",
            div { style: "display:flex; gap:16px; align-items:center; color:{FAINT};",
                span { style: "color:{INK};", "{render_page::row(&file).file}" }
                span { style: "color:#5b8def;", "— LUFS-M" }
                span { style: "color:#f59e0b;", "— LUFS-S" }
                span { style: "color:#3fb950;", "{legend}" }
                div { style: "flex:1;" }
                {checkbox("Regions", "regions", show_regions(), move |_| show_regions.toggle())}
                {checkbox("Markers", "markers", show_markers(), move |_| show_markers.toggle())}
            }
            div {
                style: "position:relative; height:250px; background:#0a0a0b; border:1px solid {RIM}; border-radius:6px; overflow:hidden; cursor:crosshair;",
                onresize: move |event: ResizeEvent| {
                    if let Ok(size) = event.get_content_box_size() && size.width > 0.0 {
                        width.set(size.width);
                    }
                },
                svg { width: "100%", height: "250", view_box: "0 0 1000 250", preserve_aspect_ratio: "none",
                    for (x0, x1, name) in regions.iter().cloned() {
                        rect { key: "r{x0}{name}", x: "{x0}", y: "0", width: "{(x1 - x0).max(1.0)}", height: "250", fill: "rgba(80,120,200,0.14)" }
                    }
                    path { d: "{plain}", fill: "#8a8f96" }
                    path { d: "{clipped}", fill: CLIP }
                    g { transform: "translate(0 66)",
                        for (y, lufs) in grid.iter().copied() {
                            line { key: "g{lufs}", x1: "0", y1: "{y}", x2: "1000", y2: "{y}", stroke: "#26262b", stroke_width: "1" }
                        }
                        if let Some((top, bottom)) = band {
                            rect { x: "0", y: "{top}", width: "1000", height: "{(bottom - top).max(1.0)}", fill: "rgba(63,185,80,0.14)" }
                        }
                        if let Some(y) = integrated {
                            line { x1: "0", y1: "{y}", x2: "1000", y2: "{y}", stroke: "#3fb950", stroke_width: "2" }
                        }
                        path { d: "{momentary}", fill: "none", stroke: "#5b8def", stroke_width: "1.2" }
                        path { d: "{short_term}", fill: "none", stroke: "#f59e0b", stroke_width: "1.6" }
                    }
                    for (x, name) in markers.iter().cloned() {
                        line { key: "m{x}{name}", x1: "{x}", y1: "0", x2: "{x}", y2: "250", stroke: "#7bc96f", stroke_width: "1" }
                    }
                    if let Some(x) = hover_x {
                        line { x1: "{x}", y1: "0", x2: "{x}", y2: "250", stroke: INK, stroke_width: "1" }
                    }
                }
                for (x0, _, name) in geometry::labels_that_fit(regions.iter().map(|(x0, x1, name)| (*x0, Some(*x1), name.clone()))) {
                    span { key: "rn{x0}{name}", style: "position:absolute; top:2px; left:{x0 / 10.0}%; font-size:10px; color:#9db4e8; padding-left:3px;", "{name}" }
                }
                for (x, _, name) in geometry::labels_that_fit(markers.iter().map(|(x, name)| (*x, None, name.clone()))) {
                    span { key: "mn{x}{name}", style: "position:absolute; bottom:2px; left:{x / 10.0}%; font-size:10px; color:#7bc96f; padding-left:3px;", "{name}" }
                }
                for (y, lufs) in grid.iter().copied().filter(|(_, lufs)| lufs % 12 == 0) {
                    span { key: "gl{lufs}", style: "position:absolute; right:4px; top:{(66.0 + y) / 2.5 - 2.0}%; font-size:9px; color:{FAINT};", "{lufs}" }
                }
                // Over everything, the pointer's: where it is, across this.
                div {
                    "data-render-hover": "",
                    style: "position:absolute; inset:0;",
                    onmousemove: move |event: MouseEvent| hover.set(Some(event.element_coordinates().x)),
                    onmouseleave: move |_| hover.set(None),
                }
            }
            div { "data-render-readout": "", style: "font-family:monospace; min-height:16px; color:{FAINT};", "{said.clone().unwrap_or_default()}" }
        }
    }
}

/// Every file: its row of numbers, the shown one lit; a press shows it.
#[component]
fn FileTable(report: RenderReport, shown: usize, running: bool, on: EventHandler<Ask>) -> Element {
    let rows: Vec<render_page::Row> = report.files.iter().map(render_page::row).collect();
    rsx! {
        div { "data-render-table": "", style: "flex:1; min-height:80px; overflow:auto; border:1px solid {RIM}; border-radius:6px; background:{PANEL};",
            div { style: "display:flex; padding:4px 8px; color:{FAINT}; border-bottom:1px solid {RIM}; position:sticky; top:0; background:{PANEL};",
                for (n, head) in render_page::HEADS.iter().enumerate() {
                    span { key: "{head}", style: "{cell_style(n)}", "{head}" }
                }
            }
            for (n, row) in rows.into_iter().enumerate() {
                {
                    let lit = n == shown;
                    let ground = if lit { "#1e3a5f" } else { "transparent" };
                    let clips = row.clips != "0" && row.clips != "–";
                    rsx! {
                        div {
                            key: "{n}",
                            "data-render-row": "{n}",
                            "data-lit": "{lit}",
                            role: "row",
                            aria_label: "{row.file}",
                            style: "display:flex; padding:3px 8px; cursor:pointer; background:{ground};",
                            onclick: move |_| if !running { on.call(Ask::Select(n)) },
                            for (c, cell) in row.cells().into_iter().enumerate() {
                                {
                                    let red = if c == 4 && clips { "color:#f87171;" } else { "" };
                                    rsx! { span { key: "{c}", style: "{cell_style(c)} {red}", "{cell}" } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The file `by` from `shown` of `count`, wrapping round.
#[must_use]
pub fn step(shown: usize, count: usize, by: isize) -> usize {
    let count = count.max(1) as isize;
    (shown as isize + by).rem_euclid(count) as usize
}

/// A column's style: the file's name wide and left, the numbers right.
fn cell_style(column: usize) -> &'static str {
    if column == 0 {
        "flex:3; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;"
    } else {
        "flex:1; text-align:right;"
    }
}

#[cfg(test)]
mod tests;
