//! The master's loudness beside its strip: momentary, short-term,
//! integrated and true peak, and the song's loudness drawn along its
//! length as it's heard. A double click on any of it measures afresh.

use dioxus::prelude::*;
use mixer::{Levels, Loudness, StripId};
use mixer_view_model::loudness::{GATE, History, PER_SECOND, height, path, said};

/// The graph's range, LUFS.
const RANGE: (f32, f32) = (-36.0, 0.0);
/// The graph's columns, and its size in them.
const COLUMNS: usize = 120;
const TALL: f64 = 60.0;
/// A true peak over this, dBTP, is too close to clipping a player.
const CEILING: f32 = -1.0;

/// The master's loudness, from the window's levels, heard at `playhead`
/// (seconds) of a song `length` long while it's `playing`.
#[component]
pub fn MasterLoudness(
    levels: ReadSignal<Vec<(StripId, Levels)>>,
    playhead: ReadSignal<f32>,
    playing: ReadSignal<bool>,
    length: ReadSignal<f64>,
    /// Measure afresh, asked of the engine's meter.
    on_reset: EventHandler<()>,
) -> Element {
    let look = ::theme::current::use_look();
    // To a tenth: what's shown, so a reading that reads the same draws nothing.
    let now = use_memo(move || {
        let tenth = |value: f32| (value * 10.0).round() / 10.0;
        let loudness = levels.read().iter().find(|(id, _)| *id == StripId::MASTER)?.1.loudness?;
        Some(Loudness {
            momentary: tenth(loudness.momentary),
            short_term: tenth(loudness.short_term),
            integrated: tenth(loudness.integrated),
            true_peak: tenth(loudness.true_peak),
        })
    });
    let mut history = use_signal(History::default);
    use_effect(move || {
        let Some(loudness) = now() else { return };
        // Measured afresh, from here or anywhere: nothing's heard yet.
        if loudness.integrated <= GATE && !history.peek().is_empty() {
            history.write().clear();
        }
        if !playing() {
            return;
        }
        let at = f64::from(playhead());
        let mut heard = history.peek().clone();
        if heard.hear(at, loudness.short_term) {
            history.set(heard);
        }
    });
    let curve = use_memo(move || path(&history.read().curve(COLUMNS, length()), RANGE, (COLUMNS as f64, TALL)));
    // The playhead's column on the graph: moved a reading at a time.
    let at = use_memo(move || {
        let song = length();
        (song > 0.0).then(|| ((f64::from(playhead()) * PER_SECOND).floor() / PER_SECOND / song).clamp(0.0, 1.0) * COLUMNS as f64)
    });
    let quiet = Loudness { momentary: -200.0, short_term: -200.0, integrated: -200.0, true_peak: -200.0 };
    let read = now().unwrap_or(quiet);
    let (ink, faint, accent, danger) = (look.chrome.text.css(), look.chrome.text_faint.css(), look.chrome.accent.css(), look.chrome.meter_danger.css());
    let peak_ink = if read.true_peak > CEILING { danger } else { ink.clone() };
    let integrated_y = (read.integrated > GATE).then(|| TALL * (1.0 - height(read.integrated, RANGE.0, RANGE.1)));
    let rows = [("M", "momentary", read.momentary, ink.clone()), ("S", "short-term", read.short_term, ink.clone()), ("TP", "true-peak", read.true_peak, peak_ink)];
    rsx! {
        div {
            "data-loudness": "",
            style: "flex:0 0 132px; height:100%; box-sizing:border-box; padding:8px 10px; display:flex; flex-direction:column; gap:6px; overflow:hidden; background:{look.mixer.strip.css()}; border-left:1px solid rgba(255,255,255,0.06); font-variant-numeric:tabular-nums; color:{ink}; user-select:none;",
            ondoubleclick: move |_| on_reset.call(()),
            div { style: "display:flex; align-items:baseline; justify-content:space-between;",
                span { "data-reading": "integrated", style: "font-size:28px; font-weight:600; line-height:32px;", "{said(read.integrated)}" }
                span { style: "font-size:11px; color:{faint};", "LUFS" }
            }
            for (label, name, value, color) in rows {
                div { key: "{name}", style: "display:flex; align-items:baseline; justify-content:space-between; font-size:13px; line-height:18px;",
                    span { style: "color:{faint};", "{label}" }
                    span { "data-reading": "{name}", style: "color:{color};", "{said(value)}" }
                }
            }
            svg {
                "data-loudness-history": "",
                view_box: "0 0 {COLUMNS} {TALL}",
                width: "112",
                height: "60",
                style: "flex:none; width:112px; height:60px;",
                if let Some(y) = integrated_y {
                    path { d: "M0,{y:.1} L{COLUMNS},{y:.1}", stroke: "{faint}", stroke_width: "0.5", fill: "none" }
                }
                if !curve.read().is_empty() {
                    path { d: "{curve}", stroke: "{accent}", stroke_width: "1.25", fill: "none" }
                }
                if let Some(x) = at() {
                    path { d: "M{x:.1},0 L{x:.1},{TALL}", stroke: "{ink}", stroke_width: "0.5", fill: "none" }
                }
            }
        }
    }
}
