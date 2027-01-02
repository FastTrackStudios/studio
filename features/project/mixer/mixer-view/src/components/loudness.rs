//! The master's loudness beside its strip: momentary, short-term,
//! integrated and true peak, and the song's loudness drawn along its
//! length as it's heard. A double click on any of it measures afresh. In a
//! song with a reference, a switch between the mix and the reference.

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

/// What opens from the panel: the shape of the window parts' button in a
/// strip (`window-parts`, which a mixer drawn elsewhere has no sheet for), in
/// the look's colours.
fn button(chrome: &::theme::look::Chrome) -> String {
    format!(
        "flex:none; height:22px; padding:0 8px; box-sizing:border-box; border:1px solid {}; border-radius:5px; \
         background:{}; color:{}; font-size:12px; font-weight:500; line-height:1; white-space:nowrap;",
        chrome.border.css(),
        chrome.surface_raised.css(),
        chrome.text.css()
    )
}

/// How wide it is folded, and its edge that folds it (in its padding), px.
const FOLDED: u32 = 14;

/// The master's loudness, from the window's levels, heard at `playhead`
/// (seconds) of a song `length` long while it's `playing`.
#[component]
pub fn MasterLoudness(
    #[props(default)] painted: bool,
    levels: ReadSignal<Vec<(StripId, Levels)>>,
    playhead: ReadSignal<f32>,
    playing: ReadSignal<bool>,
    length: ReadSignal<f64>,
    /// Measure afresh, asked of the engine's meter.
    on_reset: EventHandler<()>,
    /// What's been heard of the mix so far, the host's to read, and to clear
    /// when it's measured afresh.
    history: Signal<History>,
    /// The reference heard in the mix's place, and how far it's moved to
    /// match, dB; none in a song without one.
    #[props(default)]
    reference: Option<(bool, f64)>,
    #[props(default)] matching_status: Option<String>,
    /// The reference (`true`) or the mix pressed.
    #[props(default)]
    on_reference: EventHandler<bool>,
    /// The song heard through its mastering section, and how much louder
    /// that makes it, dB; none in a song without one.
    #[props(default)]
    mastering: Option<(bool, Option<f64>)>,
    /// With mastering (`true`) or the mix pressed.
    #[props(default)]
    on_mastering: EventHandler<bool>,
    /// Opens the mastering section.
    #[props(default)]
    on_section: Option<EventHandler<()>>,
    #[props(default)] on_browse: Option<EventHandler<()>>,
    #[props(default)] on_history: Option<EventHandler<()>>,
    #[props(default)] on_overview: Option<EventHandler<()>>,
    /// Opens the named mix snapshots.
    #[props(default)]
    on_snapshots: Option<EventHandler<()>>,
    /// Folded to its left edge, which opens it again. It measures on.
    #[props(default)]
    folded: bool,
    /// Its left edge pressed: fold it (`true`) or open it. None where it stays.
    #[props(default)]
    on_fold: Option<EventHandler<bool>>,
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
    // What's heard is the reference: no part of the mix's history.
    let aside = reference.is_some_and(|(on, _)| on);
    let mut history = history;
    use_effect(use_reactive!(|aside| {
        let Some(loudness) = now() else { return };
        if aside || !playing() {
            return;
        }
        let at = f64::from(playhead());
        let mut heard = history.peek().clone();
        if heard.hear(at, loudness.short_term) {
            history.set(heard);
        }
    }));
    let curve = use_memo(move || path(&history.read().curve(COLUMNS, length()), RANGE, (COLUMNS as f64, TALL)));
    // The playhead's column on the graph: moved a reading at a time.
    let at = use_memo(move || {
        let song = length();
        (song > 0.0).then(|| ((f64::from(playhead()) * PER_SECOND).floor() / PER_SECOND / song).clamp(0.0, 1.0) * COLUMNS as f64)
    });
    let quiet = Loudness {
        momentary: -200.0,
        short_term: -200.0,
        integrated: -200.0,
        true_peak: -200.0,
    };
    let read = now().unwrap_or(quiet);
    let (ink, faint, accent, danger) = (
        look.chrome.text.css(),
        look.chrome.text_faint.css(),
        look.chrome.accent.css(),
        look.meters.danger.css(),
    );
    let peak_ink = if read.true_peak > CEILING { danger } else { ink.clone() };
    let integrated_y = (read.integrated > GATE).then(|| TALL * (1.0 - height(read.integrated, RANGE.0, RANGE.1)));
    let rows = [
        ("M", "momentary", read.momentary, ink.clone()),
        ("S", "short-term", read.short_term, ink.clone()),
        ("TP", "true-peak", read.true_peak, peak_ink),
    ];
    let fallback = || {
        rsx! {
                div { style: "display:flex; align-items:baseline; justify-content:space-between;",
                    span { "data-reading": "integrated", style: if integrated_y.is_some() { "font-size:28px; font-weight:600; line-height:32px;" } else { "font-size:13px; line-height:32px;" }, "{said(read.integrated)}" }
                    span { style: "font-size:11px; color:{faint};", "LUFS" }
                }
                for (label, name, value, color) in rows.clone() {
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
                    if let Some(x) = at().filter(|_| !curve.read().is_empty()) {
                        path { d: "M{x:.1},0 L{x:.1},{TALL}", stroke: "{ink}", stroke_width: "0.5", fill: "none" }
                    }
                }
        }
    };
    #[cfg(target_arch = "wasm32")]
    let display = fallback();
    #[cfg(not(target_arch = "wasm32"))]
    let display = if painted {
        use mixer_canvas::readout::{Loudness, Reading, Readout};
        let data = Loudness {
            numbers: [read.integrated, read.momentary, read.short_term, read.true_peak].map(said),
            colors: [ink.clone(), faint.clone(), accent.clone(), rows[2].3.clone()],
            curve: curve(),
            integrated: integrated_y,
            cursor: at(),
        };
        rsx! {Readout{value:Reading::Loudness(data),style:"width:112px;height:170px;"}}
    } else {
        fallback()
    };
    let ground = look.mixer.strip.css();
    let rule = look.chrome.text.alpha(0.06).css();
    let button = button(&look.chrome);
    let lit = look.chrome.accent.ink_on([look.chrome.text_bright, look.chrome.surface_deep]).css();
    let edge = on_fold.map(|fold| {
        rsx! {
            button {
                "data-loudness-fold": "{folded}",
                title: if folded { "Show loudness, snapshots and reference" } else { "Hide loudness, snapshots and reference" },
                style: "position:absolute; left:0; top:0; bottom:0; width:{FOLDED - 1}px; padding:0; border:0; background:transparent; color:{faint}; font-size:12px; line-height:1; cursor:pointer;",
                ondoubleclick: move |event| event.stop_propagation(),
                onclick: move |_| fold.call(!folded),
                if folded { "‹" } else { "›" }
            }
        }
    });
    if folded {
        return rsx! {
            div { "data-loudness": "folded", style: "position:relative; flex:0 0 {FOLDED}px; height:100%; box-sizing:border-box; background:{ground}; border-left:1px solid {rule}; user-select:none;", {edge} }
        };
    }
    rsx! {
        div { style: "position:relative; flex:none; height:100%;",
        div {
            "data-loudness": "",
            style: "width:132px; height:100%; box-sizing:border-box; padding:8px 8px 8px 12px; display:flex; flex-direction:column; gap:6px; overflow:auto; background:{ground}; border-left:1px solid {rule}; font-variant-numeric:tabular-nums; color:{ink}; user-select:none;",
            ondoubleclick: move |_| on_reset.call(()),
            {display}
            Calibrated {levels}
            if let Some(open)=on_history{
                button{"data-master-history":"open",title:"The loudness of the song, or of the selection or loop · Ctrl+Alt+H",
                    style:"{button}",
                    ondoubleclick:move|e|e.stop_propagation(),onclick:move |_|open.call(()),"Loudness…"}
            }
            if let Some((on, db)) = reference {
                div { style: "display:flex; height:22px; flex:none; border-radius:5px; overflow:hidden; background:{rule};",
                    // A switch pressed twice fast is two presses, not a reset.
                    ondoubleclick: move |event| event.stop_propagation(),
                    for (label, name, is) in [("Mix", "mix", false), ("Ref", "reference", true)] {
                        div {
                            key: "{name}",
                            "data-hear": "{name}",
                            "data-on": "{on == is}",
                            role: "button",
                            style: if on == is { "flex:1; display:flex; align-items:center; justify-content:center; font-size:12px; font-weight:600; cursor:pointer; background:{accent}; color:{lit};" } else { "flex:1; display:flex; align-items:center; justify-content:center; font-size:12px; cursor:pointer; color:{faint};" },
                            onclick: move |_| on_reference.call(is),
                            "{label}"
                        }
                    }
                }
                if on {
                    if let Some(status)=matching_status {
                        div { "data-reading":"pending",style:"font-size:11px;color:{faint};text-align:right;","{status}" }
                    } else {
                    div { "data-reading": "matched", style: "font-size:11px; color:{faint}; text-align:right;", "{db:+.1} dB" } }
                }
            }
            if let Some((on, louder)) = mastering {
                div { title: "The song with its mastering section or without, at the same loudness",
                    style: "display:flex; height:22px; flex:none; border-radius:5px; overflow:hidden; background:{rule};",
                    ondoubleclick: move |event| event.stop_propagation(),
                    for (label, name, is) in [("Mix", "mix", false), ("Master", "mastering", true)] {
                        div {
                            key: "{name}",
                            "data-hear-mastering": "{name}",
                            "data-on": "{on == is}",
                            role: "button",
                            style: if on == is { "flex:1; display:flex; align-items:center; justify-content:center; font-size:12px; font-weight:600; cursor:pointer; background:{accent}; color:{lit};" } else { "flex:1; display:flex; align-items:center; justify-content:center; font-size:12px; cursor:pointer; color:{faint};" },
                            onclick: move |_| on_mastering.call(is),
                            "{label}"
                        }
                    }
                }
                if let Some(db) = louder.filter(|_| on) {
                    div { "data-reading": "mastering-louder", title: "How much louder it is, which is taken off while you listen", style: "font-size:11px; color:{faint}; text-align:right;", "{db:+.1} dB matched" }
                }
            }
            if let Some(open) = on_section {
                button { "data-mastering": "open", title: "Effects for the finished file, after the mix's master", style: "{button}", ondoubleclick: move |e| e.stop_propagation(), onclick: move |_| open.call(()), "Mastering…" }
            }
            if let Some(overview)=on_overview{
                button{style:"{button}",ondoubleclick:move|e|e.stop_propagation(),onclick:move |_|overview.call(()),"Mix overview"}
            }
            if let Some(snapshots)=on_snapshots{
                button{"data-snapshots":"open",title:"Store the mix, or go back to a stored one",style:"{button}",ondoubleclick:move|e|e.stop_propagation(),onclick:move |_|snapshots.call(()),"Snapshots…"}
            }
            if let Some(browse)=on_browse{
                button{style:"{button}",ondoubleclick:move|e|e.stop_propagation(),onclick:move |_|browse.call(()),"Reference…"}
            }
        }
        {edge}
        }
    }
}

/// The reference changes the markings, never the engine's hold or clip threshold.
#[derive(Clone, Copy, Default, PartialEq)]
enum Scale {
    #[default]
    Full,
    K20,
    K14,
    K12,
}

impl Scale {
    fn next(self) -> Self {
        match self {
            Self::Full => Self::K20,
            Self::K20 => Self::K14,
            Self::K14 => Self::K12,
            Self::K12 => Self::Full,
        }
    }

    fn reference(self) -> (&'static str, f32) {
        match self {
            Self::Full => ("dBFS", 0.),
            Self::K20 => ("K-20", 20.),
            Self::K14 => ("K-14", 14.),
            Self::K12 => ("K-12", 12.),
        }
    }

    fn reading(self, amplitude: f32) -> Option<i32> {
        (amplitude > 0.).then(|| ((20. * amplitude.log10() + self.reference().1) * 10.).round() as i32)
    }
}

/// A separate leaf so a moving RMS value leaves the history alone.
#[component]
fn Calibrated(levels: ReadSignal<Vec<(StripId, Levels)>>) -> Element {
    let chrome = &::theme::current::use_look().chrome;
    let (button, dim) = (button(chrome), chrome.text_dim.css());
    let mut scale = use_signal(Scale::default);
    let reading = use_memo(move || {
        let value = levels
            .read()
            .iter()
            .find(|(id, _)| *id == StripId::MASTER)
            .map(|(_, value)| *value)
            .unwrap_or_default();
        (
            scale().reading(value.rms_left.max(value.rms_right)),
            scale().reading(value.hold_left.max(value.hold_right)),
        )
    });
    let (name, offset) = scale().reference();
    let zero = 0. - offset;
    let (rms, peak) = reading();
    let label = |value: Option<i32>| value.map_or_else(|| "–".to_owned(), |n| format!("{:+.1}", n as f32 / 10.));
    let rms = label(rms);
    let peak = label(peak);
    rsx! {
        button {
            "data-meter-scale":name,
            style:"{button} height:36px; padding:0 6px; display:grid; grid-template-columns:auto 1fr auto; align-items:center; font-size:10px; font-variant-numeric:tabular-nums;",
            title:"Master post-fader · louder side · zero at {zero} dBFS · click to change scale",
            onclick:move |_| scale.set(scale().next()),
            ondoubleclick:move |event| { event.stop_propagation(); scale.set(Scale::Full); },
            span {style:"grid-row:span 2; font-weight:600;", "{name}"}
            span {style:"color:{dim};", "RMS"} span {style:"text-align:right;", "{rms}"}
            span {style:"color:{dim};", "Hold"} span {style:"text-align:right;", "{peak}"}
        }
    }
}

#[test]
fn calibration_preserves_hold_decay_and_full_scale_clips() {
    let mut scale = Scale::Full;
    for offset in [0., 20., 14., 12.] {
        assert_eq!(scale.reading(10_f32.powf(-offset / 20.)), Some(0));
        assert_eq!(scale.reading(0.), None);
        let levels = Levels {
            clips: 1,
            ..Default::default()
        }
        .after_block(1.1, 0.);
        assert!(levels.clipped());
        assert!(!levels.after_block(1., 0.).clipped());
        let held = scale.reading(levels.hold_left).unwrap();
        let next = scale.reading(levels.after_block(0., 0.).hold_left).unwrap();
        assert!((3..=4).contains(&(held - next)));
        assert!(levels.clipped_since(0));
        assert!(!levels.clipped_since(1));
        scale = scale.next();
    }
    assert!(scale == Scale::Full);
}
