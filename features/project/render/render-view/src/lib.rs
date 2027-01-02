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
use window_parts::{Button, Choices, Field, Head, Item, Tick, Tone, look};

use crate::bounce::BounceStatus;
use crate::geometry::{hold_text, loudness_line, loudness_y, meter_at, meter_marks, readout, silent_end, waveform};
use crate::setup::{ALWAYS_WHOLE, HEARD, Heard, LEVELS, MASTERING, OVER, Over, SAMPLES, SONGS, Setup, Songs, TAIL};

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
    /// Keep the form as it is under a name, in place of one already called so.
    SavePreset(String, Box<Setup>),
    /// Forget the preset of this name.
    DeletePreset(String),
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

const INK: &str = look::TEXT;
const FAINT: &str = look::SECOND;
const GROUND: &str = look::CARD;
const PANEL: &str = look::GROUND;
const RIM: &str = look::LINE;
const ACCENT: &str = look::LIT;
const CLIP: &str = look::BAD;
/// A solo button's own yellow.
const SOLO: &str = "#facc15";
const WARNING: &str = look::WARN;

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
    /// The forms kept under a name, on this computer.
    #[props(default)]
    presets: Vec<(String, Setup)>,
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
            style: "display:flex; flex-direction:column; gap:12px; width:100%; height:100%; padding:14px 16px 16px; box-sizing:border-box; background:{GROUND}; color:{INK}; font-size:13px; overflow:hidden;",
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
                _ => rsx! { SetupPage { masters, setup, tracks, soloed, without, refused, browses, in_a_set, past, presets, on } },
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

/// A line of the form: its label, then what `children` offer.
#[component]
fn Line(label: String, children: Element) -> Element {
    rsx! {
        div { style: "display:flex; align-items:center; gap:8px;",
            span { class: "fts-w-note", style: "flex:none; width:96px;", "{label}" }
            {children}
        }
    }
}

/// A row of choices, the chosen one lit.
fn choices<T: Copy + PartialEq + 'static>(label: &str, options: &[(T, &str)], now: T, mut pick: impl FnMut(T) + 'static) -> Element {
    let values: Vec<T> = options.iter().map(|(value, _)| *value).collect();
    rsx! {
        Line { label,
            // As wide as there is room for: on a phone the choices wrap.
            div { style: "min-width:0;",
                Choices {
                    names: options.iter().map(|(_, name)| (*name).to_owned()).collect::<Vec<_>>(),
                    lit: values.iter().position(|value| *value == now).into_iter().collect::<Vec<_>>(),
                    mark: label,
                    onpick: move |n: usize| if let Some(value) = values.get(n) { pick(*value) },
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
    presets: Vec<(String, Setup)>,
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
    let ready = now.ready();
    let version_names = now
        .versions
        .iter()
        .map(|version| version.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let seconds = !bouncing && now.over == Over::Seconds;
    // A set's songs share no tracks: each its own buses.
    let mut sources = HEARD;
    let picked = now.songs == Songs::This && !now.buses.is_empty();
    if picked {
        sources[1].1 = "Mix and selected stems";
    }
    let heard: &[(Heard, &str)] = if now.songs == Songs::Set { &HEARD[..2] } else { &sources };
    let labels = now.buses.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(", ");
    let without = match now.heard {
        _ if bouncing => &without.whole_mix,
        Heard::Versions => &without.whole_mix,
        Heard::Stems => &without.stems,
        Heard::Alone => &without.alone,
        Heard::Master | Heard::MixAndBuses => &without.mix,
    };
    let go = match bounce {
        Some(bounce) => Ask::Bounce(bounce),
        None => Ask::Render(request.clone()),
    };
    rsx! {
        Head { title: "Render", onclose: move |()| on.call(Ask::Close),
            {masters}
            {button("Album…", "album", false, move |()| on.call(Ask::Album))}
        }
        // Taller than the window (a phone's), it scrolls: Render stays in reach.
        div { style: "flex:0 1 auto; min-height:0; overflow-y:auto; border:1px solid {RIM}; border-radius:8px; background:{PANEL};",
            div { style: "display:flex; flex-direction:column; gap:8px; padding:12px;",
                Presets { setup, presets, on }
                if in_a_set {
                    {choices("Songs", &SONGS, now.songs, move |songs| {
                        let mut setup = setup.write();
                        setup.songs = songs;
                        if songs == Songs::Set && !matches!(setup.heard, Heard::Master | Heard::MixAndBuses) {
                            setup.heard = Heard::MixAndBuses;
                        }
                    })}
                }
                {choices("Source", heard, now.heard, move |heard| setup.write().heard = heard)}
                if now.asks_mastering() {
                    {choices("Master", &MASTERING, now.mastering, move |mastering| setup.write().mastering = mastering)}
                }
                if picked && now.heard!=Heard::Master {
                    Line {label:"Selected", span {"data-render-picked":"",style:"max-height:64px;overflow:auto", "{labels}"} }
                }
                if !bouncing && now.heard == Heard::Versions {
                    Line { label: "Versions",
                        span { "data-render-versions": "{now.versions.len()}", style: "min-width:0;max-height:64px;overflow:auto",
                            if now.versions.len() > 1 { "{version_names}" } else { "Select the tracks that differ first, such as a vocal per language" }
                        }
                    }
                }
                if !bouncing && now.heard == Heard::Master && !soloed.is_empty() {
                    div { "data-render-soloed": "{soloed.len()}", style: "display:flex; align-items:center; gap:8px;",
                        span { style: "width:96px;" }
                        span { style: "min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; padding:4px 10px; border-radius:6px; background:{SOLO}; color:{PANEL}; font-weight:600;", {solo_line(&soloed)} }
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
                    Line { label: "Bounds", span { "data-render-bounds": "whole", {ALWAYS_WHOLE} } }
                } else {
                    {choices("Bounds", &OVER, now.over, move |over| setup.write().over = over)}
                }
                if seconds {
                    Line { label: "",
                        span { class: "fts-w-note", "Start (s)" }
                        Field { value: now.start.clone(), oninput: move |said| setup.write().start = said, inputmode: "decimal", "data-render-start": "", aria_label: "Start (s)", style: "width:108px;" }
                        span { class: "fts-w-note", "End (s)" }
                        Field { value: now.end.clone(), oninput: move |said| setup.write().end = said, inputmode: "decimal", "data-render-end": "", aria_label: "End (s)", style: "width:108px;" }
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
                    Line { label: "File name",
                        Field {
                            value: now.pattern.clone(),
                            oninput: move |said| setup.write().pattern = said,
                            "data-render-name": "",
                            aria_label: "File name",
                            style: "flex:1 1 0;",
                        }
                    }
                }
                Line { label: "Folder",
                    Field {
                        value: now.folder.clone(),
                        oninput: move |said| setup.write().folder = said,
                        "data-render-folder": "{now.folder}",
                        aria_label: "Folder",
                        title: "In the song's folder, or a whole path",
                        style: "flex:1 1 0;",
                    }
                    if browses {
                        {button("Choose…", "folder", false, move |_| choose_folder())}
                    }
                }
                if !bouncing {
                    div { style: "color:{FAINT};", "{render::format_line(request.format)} · $project, $track, $tracknumber, $region name the files" }
                }
            }
        }
        if past.iter().any(|report| report.saved.is_some()) {
            div { class: "fts-w-list well",
                span { class: "fts-w-note", style: "flex:none; padding:4px 8px;", "Past renders" }
                for (n, report) in past.into_iter().filter(|report| report.saved.is_some()).take(8).enumerate() {
                    {
                        let saved = report.saved.clone().unwrap_or_default();
                        let said = past_line(&report);
                        rsx! {
                            Item {
                                key: "{saved}",
                                onpress: move |()| on.call(Ask::Open(saved.clone())),
                                "data-render-past": "{n}",
                                aria_label: "{said}",
                                span { class: "fts-w-item-name", "{said}" }
                            }
                        }
                    }
                }
            }
        }
        div { style: "flex:1;" }
        div { style: "flex:none; display:flex; justify-content:flex-end; align-items:center; gap:8px;",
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
            Button {
                tone: Tone::Main,
                disabled: !ready,
                onpress: move |()| on.call(go.clone()),
                "data-render-button": "render",
                "Render"
            }
        }
    }
}

/// The forms kept under a name: a press fills the form in, Save keeps it as
/// it is now, Delete forgets the one named.
#[component]
fn Presets(mut setup: Signal<Setup>, presets: Vec<(String, Setup)>, on: EventHandler<Ask>) -> Element {
    let mut name = use_signal(String::new);
    let typed = name().trim().to_owned();
    let (names, forms): (Vec<String>, Vec<Setup>) = presets.into_iter().unzip();
    let at = names.iter().position(|kept| *kept == typed);
    // Lit while the form is still as the preset has it.
    let lit = at.filter(|n| setup.read().with(&forms[*n]) == *setup.read());
    let (picked, saved, deleted) = (names.clone(), typed.clone(), typed.clone());
    rsx! {
        if !names.is_empty() {
            Line { label: "Preset",
                div { style: "min-width:0;",
                    Choices {
                        names,
                        lit: lit.into_iter().collect::<Vec<_>>(),
                        mark: "Preset",
                        onpick: move |n: usize| {
                            let next = setup.peek().with(&forms[n]);
                            setup.set(next);
                            name.set(picked[n].clone());
                        },
                    }
                }
            }
        }
        Line { label: "Save as",
            Field {
                value: name(),
                oninput: move |said| name.set(said),
                "data-render-preset": "",
                aria_label: "Preset name",
                placeholder: "Preset name",
                style: "flex:1 1 0; min-width:0;",
            }
            Button {
                disabled: typed.is_empty(),
                onpress: move |()| on.call(Ask::SavePreset(saved.clone(), Box::new(setup.peek().clone()))),
                "data-render-button": "save-preset",
                "Save"
            }
            if at.is_some() {
                {button("Delete", "delete-preset", false, move |()| {
                    on.call(Ask::DeletePreset(deleted.clone()));
                    name.set(String::new());
                })}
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
fn button(label: &str, mark: &str, main: bool, onpress: impl FnMut(()) + 'static) -> Element {
    rsx! {
        Button { tone: if main { Tone::Main } else { Tone::Plain }, onpress, "data-render-button": "{mark}", "{label}" }
    }
}

/// A checkbox and its label.
fn checkbox(label: &str, mark: &str, on: bool, mut ontick: impl FnMut(()) + 'static) -> Element {
    rsx! {
        Tick { on, label, ontick: move |_| ontick(()), "data-render-check": "{mark}", "data-on": "{on}" }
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
        div { "data-render-silent-end": "{silent}", style: "color:{WARNING};",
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
        Head { title: "Render", onclose: move |()| on.call(Ask::Close),
            span { class: "fts-w-note", "data-render-format": "", "{report.format}" }
        }
        div { style: "display:flex; flex-direction:column; gap:6px;",
            div { "data-render-progress": "{progress:.0}", style: "height:10px; border-radius:5px; background:{PANEL}; border:1px solid {RIM}; overflow:hidden;",
                div { style: "height:100%; width:{progress}%; background:{ACCENT};" }
            }
            div { "data-render-status": "{status}", style: "text-align:center;", "{status}" }
        }
        MasterMeter { meter: report.meter.clone() }
        if let Some(selected)=file.as_ref(){
            for loss in &selected.losses {div {style: "color:{WARNING};", "{loss}"}}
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
        div { "data-render-waveform": "{file.path}", style: "height:150px; background:{PANEL}; border:1px solid {RIM}; border-radius:6px; overflow:hidden;",
            svg { width: "100%", height: "150", view_box: "0 0 1000 150", preserve_aspect_ratio: "none",
                for (top, plain, clipped) in lanes {
                    g { key: "{top}", transform: "translate(0 {top})",
                        line { x1: "0", y1: "{lane / 2.0}", x2: "1000", y2: "{lane / 2.0}", stroke: RIM, stroke_width: "1" }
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
                style: "position:relative; height:250px; background:{PANEL}; border:1px solid {RIM}; border-radius:6px; overflow:hidden; cursor:crosshair;",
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
                            line { key: "g{lufs}", x1: "0", y1: "{y}", x2: "1000", y2: "{y}", stroke: RIM, stroke_width: "1" }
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
                    let ground = if lit { "#22395f" } else { "transparent" };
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
                                    let ink = if c == 4 && clips { CLIP } else { "inherit" };
                                    rsx! { span { key: "{c}", style: "{cell_style(c)} color:{ink};", "{cell}" } }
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
