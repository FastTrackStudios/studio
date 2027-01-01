//! What a sound goes through on its way to the master, as a picture
//! (`listen.trace_sound`): each EQ's curve and all of them together, the
//! gain at every stage, and the other layers of the same drum.

use dioxus::prelude::*;
use render::{LayerTraced, SoundTraced, Step, StepKind, TraceSound, Way};
use track::TrackId;
use window_parts::{Choices, Corner, look};

use crate::screen::Screen;

/// The graph's size, px, and the dB it reaches either way.
const WIDE: f64 = 480.0;
const TALL: f64 = 180.0;
const RANGE_DB: f64 = 18.0;
/// The EQs' own curves, in turn.
const INKS: [&str; 6] = ["#5aa9e6", "#f2a65a", "#7bc47f", "#c792ea", "#ef6f6c", "#4dc4c0"];

fn x(hz: f64) -> f64 {
    (hz / 20.0).ln() / 1_000f64.ln() * WIDE
}

fn y(db: f64) -> f64 {
    TALL / 2.0 - (db / RANGE_DB).clamp(-1.0, 1.0) * (TALL / 2.0 - 2.0)
}

/// A curve over `hz` as an svg path.
fn path(hz: &[f64], db: &[f64]) -> String {
    let mut out = String::new();
    for (n, (hz, db)) in hz.iter().zip(db).enumerate() {
        out.push_str(&format!("{}{:.1} {:.1}", if n == 0 { 'M' } else { 'L' }, x(*hz).max(0.0), y(*db)));
    }
    out
}

/// A gain with its sign, a real minus; silence as `−∞`.
fn said(db: Option<f64>) -> String {
    match db {
        None => "−∞ dB".into(),
        Some(db) if db.abs() < 0.05 => "0.0 dB".into(),
        Some(db) => format!("{db:+.1} dB").replace('-', "−"),
    }
}

/// What a step is, beside whose it is.
fn what(step: &Step) -> String {
    let automated = if step.automated { ", automated" } else { "" };
    let what = match step.kind {
        StepKind::Trim => "Trim".into(),
        StepKind::PreFx => "Before effects".into(),
        StepKind::Eq | StepKind::Chain => step.name.clone(),
        StepKind::Send => format!("Send to {}", step.name),
        StepKind::Fader => "Fader".into(),
    };
    format!("{what}{automated}")
}

/// The colour of each EQ on a way, by its place among its steps.
fn inks(way: &Way) -> Vec<Option<&'static str>> {
    let mut eqs = 0..;
    way.steps
        .iter()
        .map(|step| (!step.eq_db.is_empty()).then(|| INKS[eqs.next().unwrap_or(0) % INKS.len()]))
        .collect()
}

/// The layers of the sound shown that play its drum.
fn beside(traced: &SoundTraced, shown: &LayerTraced) -> Vec<LayerTraced> {
    let same = |layer: &&LayerTraced| layer.track != shown.track && shown.plays.is_some() && layer.plays == shown.plays;
    traced.layers.iter().filter(same).cloned().collect()
}

#[component]
pub fn Window() -> Element {
    let screen: Screen = use_context();
    let track = (screen.sound_path)();
    rsx! {
        if let Some(track) = track {
            Panel { key: "{track.0}", track }
        }
    }
}

#[component]
fn Panel(track: TrackId) -> Element {
    let screen: Screen = use_context();
    let mut open = screen.sound_path;
    let mut picked = use_signal(|| None::<TrackId>);
    let mut way = use_signal(|| 0usize);
    // To the second: automation is read where the playhead is, and nothing
    // is asked again between.
    let at = use_memo(move || f64::from(screen.playhead.read().max(0.0)).floor());
    let mut traced = use_signal(|| None::<Result<SoundTraced, String>>);
    let asking = screen.clone();
    use_effect(move || {
        // Asked again when anything in the song changed.
        let _song = asking.project.read();
        let asked = TraceSound {
            tracks: vec![track],
            at: at(),
            alone: false,
        };
        let answer = asking
            .run_request(actions::Action::Listen(render::ListenAction::TraceSound(asked)))
            .map_err(|why| why.to_string())
            .and_then(|answer| serde_json::from_value::<SoundTraced>(answer.unwrap_or_default()).map_err(|why| why.to_string()));
        if traced.peek().as_ref() != Some(&answer) {
            traced.set(Some(answer));
        }
    });
    let name = screen
        .project
        .read()
        .tracks
        .get(track)
        .map(|track| track.name.clone())
        .unwrap_or_default();
    crate::screen::use_dialog_keys();
    rsx! {
        Corner {
            title: "{name} · To the master",
            width: 520,
            over: 32,
            onclose: move |()| open.set(None),
            "data-sound-path": "open",
            match &*traced.read() {
                None => rsx! {},
                Some(Err(why)) => rsx! { div { class: "fts-w-note", "{why}" } },
                Some(Ok(traced)) => {
                    let names: Vec<String> = traced.layers.iter().map(|layer| layer.name.clone()).collect();
                    let tracks: Vec<TrackId> = traced.layers.iter().map(|layer| layer.track).collect();
                    let lit = tracks.iter().position(|one| Some(*one) == picked().or(Some(track))).unwrap_or(0);
                    rsx! {
                        for (n, finding) in traced.findings.iter().enumerate() {
                            div { key: "{n}", "data-finding": "{n}", style: "line-height:18px;", "{finding}" }
                        }
                        if names.len() > 1 {
                            div { style: "overflow-x:auto; flex:none;",
                                Choices { names, lit: vec![lit], mark: "layer",
                                    onpick: move |n: usize| { picked.set(tracks.get(n).copied()); way.set(0); }
                                }
                            }
                        }
                        if let Some(layer) = traced.layers.get(lit) {
                            if layer.ways.len() > 1 {
                                Choices {
                                    names: layer.ways.iter().enumerate().map(|(n, way)| {
                                        if n == 0 { "Main".to_owned() } else { format!("By {}", way.through.get(1).cloned().unwrap_or_default()) }
                                    }).collect(),
                                    lit: vec![way()],
                                    mark: "way",
                                    onpick: move |n| way.set(n),
                                }
                            }
                            if let Some(shown) = layer.ways.get(way()) {
                                Graph { hz: traced.hz.clone(), way: shown.clone(), beside: beside(traced, layer) }
                                Stages { way: shown.clone() }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Each EQ's curve, the sum of them, and the sum of each layer beside it.
#[component]
fn Graph(hz: Vec<f64>, way: Way, beside: Vec<LayerTraced>) -> Element {
    let chrome = &::theme::current::use_look().chrome;
    let (rule, faint, ink) = (chrome.text.alpha(0.12).css(), chrome.text_faint.css(), chrome.text_bright.css());
    let inks = inks(&way);
    rsx! {
        svg {
            "data-sound-path-graph": "",
            width: "{WIDE}", height: "{TALL}", view_box: "0 0 {WIDE} {TALL}", style: "flex:none; display:block;",
            for db in [-12.0, -6.0, 0.0, 6.0, 12.0] {
                path { key: "{db}", d: "M0 {y(db):.1}H{WIDE}", stroke: "{rule}", stroke_width: if db == 0.0 { "1.5" } else { "0.75" }, fill: "none" }
            }
            for at in [100.0, 1_000.0, 10_000.0] {
                path { key: "{at}", d: "M{x(at):.1} 0V{TALL}", stroke: "{rule}", stroke_width: "0.75", fill: "none" }
            }
            for other in beside.iter().filter(|layer| !layer.ways.is_empty()) {
                path { key: "{other.track.0}", d: path(&hz, &other.ways[0].eq_db), stroke: "{faint}", stroke_width: "1", stroke_dasharray: "3 3", fill: "none" }
            }
            for (n, (step, colour)) in way.steps.iter().zip(&inks).enumerate() {
                if let Some(colour) = colour {
                    path { key: "{n}", "data-eq-share": "{n}", d: path(&hz, &step.eq_db), stroke: "{colour}", stroke_width: "1.25", fill: "none" }
                }
            }
            path { "data-eq-sum": "", d: path(&hz, &way.eq_db), stroke: "{ink}", stroke_width: "2.25", fill: "none" }
        }
        div { class: "fts-w-note", style: "display:flex; justify-content:space-between; flex:none; font-size:12px;",
            span { "20 Hz" }
            span { if beside.is_empty() { "White: every EQ together" } else { "White: every EQ together. Dashed: the other layers" } }
            span { "20 kHz" }
        }
    }
}

/// The gain at every stage, and what isn't in the sums.
#[component]
fn Stages(way: Way) -> Element {
    let inks = inks(&way);
    rsx! {
        div { class: "fts-w-list",
            for (n, (step, colour)) in way.steps.iter().zip(inks).enumerate() {
                div { key: "{n}", class: "fts-w-row", "data-stage": "{n}",
                    span { style: "flex:none; width:10px; height:3px; margin-right:8px; background:{colour.unwrap_or(\"transparent\")};" }
                    span { class: "fts-w-row-name", "{step.on}" }
                    span { class: "fts-w-note", style: "margin-right:12px;", "{what(step)}" }
                    span { style: if step.gain_db.is_none() { format!("color:{}; font-variant-numeric:tabular-nums;", look::WARN) } else { "font-variant-numeric:tabular-nums;".to_owned() }, "{said(step.gain_db)}" }
                }
            }
            div { class: "fts-w-row", "data-stage": "sum",
                span { class: "fts-w-row-name", "Altogether" }
                strong { style: "font-variant-numeric:tabular-nums;", "{said(way.gain_db)}" }
            }
            for (n, left) in way.left_out.iter().enumerate() {
                div { key: "left-{n}", class: "fts-w-row", "data-left-out": "{n}",
                    span { class: "fts-w-row-name", "{left.on}" }
                    span { class: "fts-w-note", "{left.name}: {left.why.said()}, not in the sum" }
                }
            }
        }
    }
}

#[test]
fn a_boost_is_drawn_above_the_middle_and_a_gain_is_said_with_its_sign() {
    assert_eq!(path(&[20.0, 20_000.0], &[0.0, 18.0]), "M0.0 90.0L480.0 2.0");
    assert!(y(-6.0) > TALL / 2.0 && y(40.0) >= 0.0);
    assert_eq!([said(Some(-3.0)), said(Some(0.0)), said(None)], ["−3.0 dB", "0.0 dB", "−∞ dB"]);
}
