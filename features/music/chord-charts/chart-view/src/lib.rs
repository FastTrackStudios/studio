//! The chart, for reading from a music stand and for editing: the song's
//! sections and bars, each bar's chord line in its rhythm (a chord over
//! the beat it's written on, a push marked, a rest drawn, the beats
//! slashed), key, tempo and meter changes, repeats, the words under the
//! bars, and the bar playing lit with the page following it.
//!
//! **Laid out here, not engraved.** The engraver makes a printed page:
//! fixed width, drawn whole as SVG, a bar a group of paths. A performer
//! reads this on a tablet in portrait or a phone, so the bars reflow to
//! the width (two a row on a phone, four on a tablet: [`gesture::rows`]),
//! each bar is an element a finger can press and the runner can name,
//! the playing bar is lit without drawing the page again, and the view
//! needs nothing but the chart's values (`chart::ChartPage`).
//!
//! **Gestures** (each a pure function in [`gesture`], tested there):
//! - press a beat: it's picked, and the song goes to that bar;
//! - with a beat picked: a chord's letter types a chord there (Enter
//!   writes it), `r` or Delete rests, `'` pushes, `+` adds a bar after,
//!   `-` takes it out; the tool buttons do the same with a finger;
//! - double-press a section's heading: rename it; drag a heading onto
//!   another: the section moves there;
//! - double-press a bar's words: type them.
//!
//! Every edit is a `chart::ChartAction` handed to `execute`, which says why
//! one was refused; the window does it to the song (`chart-editing`).

pub mod gesture;

use std::rc::Rc;

use chart::{ChartAction, ChartPage, PageBar, SlotKind};
use dioxus::prelude::*;
use gesture::{OnBeat, Typed, Typing};

/// What the view names, for scripts (`showcase_kit::point`).
pub const POINTING: &[(&str, &str)] = &[
    ("the chart", "[data-chart]"),
    ("bar {bar} of the chart", "[data-chart-bar={bar}]"),
    ("beat {beat} of bar {bar}", "[data-chart-bar={bar}] [data-beat={beat}]"),
    ("the chord on beat {beat} of bar {bar}", "[data-chart-bar={bar}] [data-chord-beat={beat}]"),
    ("the words of bar {bar}", "[data-chart-bar={bar}] [data-lyric]"),
    ("the heading of section {section}", "[data-chart-section={section}] [data-section-heading]"),
    ("the {name} heading", "[data-section-name={name}] [data-section-heading]"),
    ("the bar playing", "[data-chart-bar][data-playing=true]"),
    ("the {tool} tool of the chart", "[data-chart-tool={tool}]"),
];

/// The colours the chart is drawn in (the window gives its theme's).
#[derive(Debug, Clone, PartialEq)]
pub struct ChartLook {
    pub ground: String,
    pub ink: String,
    pub faint: String,
    pub rule: String,
    pub accent: String,
    /// The playing bar's light.
    pub playing: String,
    /// Key, tempo and meter changes.
    pub change: String,
}

impl Default for ChartLook {
    fn default() -> Self {
        ChartLook {
            ground: "#16181c".into(),
            ink: "#e8e6e1".into(),
            faint: "#6b6f78".into(),
            rule: "#3a3e46".into(),
            accent: "#4aa3ff".into(),
            playing: "rgba(74, 163, 255, 0.18)".into(),
            change: "#ff6b5e".into(),
        }
    }
}

/// The chart view. `width` and `height` are its size in pixels (the rows
/// reflow to the width); `playhead` is where the song is, seconds.
#[component]
pub fn ChartView(
    page: ChartPage,
    playhead: f64,
    width: f32,
    height: f32,
    #[props(default)] look: ChartLook,
    execute: Callback<ChartAction, Result<(), String>>,
    onseek: EventHandler<f64>,
) -> Element {
    let mut picked = use_signal(|| None::<(u32, u32)>);
    let mut typing = use_signal(|| None::<(Typing, String)>);
    let mut dragging = use_signal(|| None::<u32>);
    let mut refused = use_signal(|| None::<String>);
    let mut root: Signal<Option<Rc<MountedData>>> = use_signal(|| None);

    let per_row = gesture::bars_a_row(width);
    let rows = gesture::rows(&page, per_row);
    let playing = page.playing(playhead).map(|bar| bar.number);
    let current_section = playing.and_then(|bar| page.section_of(bar));

    // The page follows the bar playing.
    let target = gesture::follow(&rows, playing, height);
    use_effect(use_reactive!(|target| {
        let (Some(y), Some(data)) = (target, root.peek().clone()) else { return };
        spawn(async move {
            // A view that can't scroll stays where it is.
            let _ = data.scroll(dioxus::html::geometry::PixelsVector2D::new(0.0, f64::from(y)), ScrollBehavior::Instant).await;
        });
    }));

    let mut run = move |action: Option<ChartAction>| {
        let Some(action) = action else { return };
        match execute.call(action) {
            Ok(()) => refused.set(None),
            Err(why) => refused.set(Some(why)),
        }
    };
    let page_for_keys = page.clone();
    let onkeydown = move |evt: KeyboardEvent| {
        let key = evt.key().to_string();
        if let Some((what, so_far)) = typing() {
            evt.stop_propagation();
            evt.prevent_default();
            match gesture::typed(&what, &so_far, &key) {
                Typed::Still(text) => typing.set(Some((what, text))),
                Typed::Done(action) => {
                    typing.set(None);
                    run(action);
                }
                Typed::Cancelled => typing.set(None),
            }
            return;
        }
        let Some((bar, beat)) = picked() else { return };
        let Some(found) = page_for_keys.bar(bar) else { return };
        match gesture::on_beat(found, beat, &key) {
            OnBeat::Type(what, first) => {
                evt.stop_propagation();
                typing.set(Some((what, first)));
            }
            OnBeat::Do(action) => {
                evt.stop_propagation();
                run(Some(action));
            }
            OnBeat::Nothing => {}
        }
    };

    let header = header(&page, &look);
    let tools = picked().map(|(bar, beat)| tools(bar, beat, &page, &look, typing, run));
    let sections = page.sections.iter().enumerate().map(|(s, section)| {
        let number = s as u32 + 1;
        let current = current_section == Some(number);
        let renaming = match typing() {
            Some((Typing::Section { section }, text)) if section == number => Some(text),
            _ => None,
        };
        let heading_ink = if current { look.accent.clone() } else { look.ink.clone() };
        let name = section.name.clone();
        let section_rows: Vec<&gesture::Row> = rows.iter().filter(|row| row.section == number).collect();
        rsx! {
            div {
                key: "{number}",
                "data-chart-section": "{number}",
                "data-section-name": "{name}",
                "data-current": "{current}",
                div {
                    "data-section-heading": "",
                    style: "height:{gesture::HEADING_H}px; line-height:{gesture::HEADING_H}px; padding:0 8px; font-weight:700; font-size:15px; color:{heading_ink}; border-bottom:1px solid {look.rule}; cursor:grab;",
                    onmousedown: move |_| dragging.set(Some(number)),
                    onmouseup: move |_| {
                        if let Some(from) = dragging.take() {
                            run(gesture::drop_section(from, number));
                        }
                    },
                    // A new name is typed from nothing (Escape keeps the old).
                    ondoubleclick: move |_| typing.set(Some((Typing::Section { section: number }, String::new()))),
                    match renaming {
                        Some(text) => rsx! { span { style: "background:{look.accent}; color:#000; padding:0 3px;", "{text}|" } },
                        None => rsx! { "{name}" },
                    }
                }
                for row in section_rows {
                    div {
                        key: "{row.top}",
                        style: "display:flex; flex-direction:row;",
                        for number in row.bars.iter().copied() {
                            if let Some(bar) = page.bar(number) {
                                Bar {
                                    key: "{number}",
                                    bar: bar.clone(),
                                    width_pct: 100.0 / per_row as f32,
                                    words_row: row.words,
                                    playing: playing == Some(number),
                                    picked: picked().and_then(|(b, beat)| (b == number).then_some(beat)),
                                    typing: typing(),
                                    look: look.clone(),
                                    onpick: move |beat: u32| {
                                        picked.set(Some((number, beat)));
                                        if let Some(root) = root.peek().clone() {
                                            spawn(async move {
                                                let _ = root.set_focus(true).await;
                                            });
                                        }
                                    },
                                    onseek: move |at: f64| onseek.call(at),
                                    playhead,
                                    ontype: move |what: Typing| typing.set(Some((what, String::new()))),
                                    onwords: move |(what, words): (Typing, String)| typing.set(Some((what, words))),
                                }
                            }
                        }
                    }
                }
            }
        }
    });
    let refusal = refused().map(|why| rsx! { div { "data-chart-refusal": "", style: "padding:4px 8px; color:{look.change}; font-size:12px;", "{why}" } });

    rsx! {
        div {
            "data-chart": "",
            tabindex: 0,
            style: "position:relative; width:{width}px; height:{height}px; overflow-y:auto; overflow-x:hidden; background:{look.ground}; color:{look.ink}; font-family:Fira Sans, DejaVu Sans, sans-serif; outline:none;",
            onmounted: move |evt| root.set(Some(evt.data())),
            onkeydown,
            onmouseup: move |_| dragging.set(None),
            {header}
            {tools}
            {refusal}
            {sections}
        }
    }
}

/// The page's header: its title, the key, tempo and meter it opens in.
fn header(page: &ChartPage, look: &ChartLook) -> Element {
    let key = page.key.clone().map(|key| format!("Key {key}")).unwrap_or_default();
    let tempo = page.tempo.map(|bpm| format!("{bpm:.0} bpm")).unwrap_or_default();
    let meter = format!("{}/{}", page.meter.0, page.meter.1);
    rsx! {
        div {
            "data-chart-header": "",
            style: "height:{gesture::HEADER_H}px; padding:6px 8px 0; box-sizing:border-box;",
            div { style: "font-size:18px; font-weight:700;", "{page.title}" }
            div { style: "font-size:12px; color:{look.faint};", "{key}  ·  {tempo}  ·  {meter}" }
        }
    }
}

/// The tools for a picked beat, for a finger: rest, push, a bar more or
/// less, a key, words.
fn tools(
    bar: u32,
    beat: u32,
    page: &ChartPage,
    look: &ChartLook,
    mut typing: Signal<Option<(Typing, String)>>,
    mut run: impl FnMut(Option<ChartAction>) + Copy + 'static,
) -> Element {
    let pushed = page
        .bar(bar)
        .map(|found| found.slots.iter().any(|slot| slot.at == (beat - 1) * found.beat_ticks() && matches!(slot.kind, SlotKind::Chord { pushed: true, .. })))
        .unwrap_or(false);
    let words = page.bar(bar).and_then(|found| found.lyric.clone()).unwrap_or_default();
    let button = format!("padding:3px 8px; margin-right:4px; border:1px solid {}; border-radius:4px; font-size:12px; cursor:pointer;", look.rule);
    rsx! {
        div {
            "data-chart-tools": "",
            style: "position:sticky; top:0; z-index:2; display:flex; flex-wrap:wrap; padding:4px 8px; background:{look.ground}; border-bottom:1px solid {look.rule}; font-size:12px;",
            span { style: "color:{look.faint}; margin-right:8px; line-height:22px;", "Bar {bar}, beat {beat}" }
            div { "data-chart-tool": "chord", style: "{button}", onclick: move |_| typing.set(Some((Typing::Chord { bar, beat }, String::new()))), "Chord" }
            div { "data-chart-tool": "rest", style: "{button}", onclick: move |_| run(Some(ChartAction::SetRest { bar, beat })), "Rest" }
            div { "data-chart-tool": "push", style: "{button}", onclick: move |_| run(Some(ChartAction::SetPush { bar, beat, pushed: !pushed })), if pushed { "Unpush" } else { "Push" } }
            div { "data-chart-tool": "add-bar", style: "{button}", onclick: move |_| run(Some(ChartAction::AddBar { after: bar })), "+ Bar" }
            div { "data-chart-tool": "remove-bar", style: "{button}", onclick: move |_| run(Some(ChartAction::RemoveBar { bar })), "− Bar" }
            div { "data-chart-tool": "key", style: "{button}", onclick: move |_| typing.set(Some((Typing::Key { bar }, String::new()))), "Key" }
            div { "data-chart-tool": "words", style: "{button}", onclick: move |_| typing.set(Some((Typing::Words { bar }, words.clone()))), "Words" }
        }
    }
}

/// One bar: its changes, its beats slashed with each chord over the beat
/// it's written on, its words under it.
#[component]
fn Bar(
    bar: PageBar,
    width_pct: f32,
    words_row: bool,
    playing: bool,
    picked: Option<u32>,
    typing: Option<(Typing, String)>,
    look: ChartLook,
    playhead: f64,
    onpick: EventHandler<u32>,
    onseek: EventHandler<f64>,
    ontype: EventHandler<Typing>,
    onwords: EventHandler<(Typing, String)>,
) -> Element {
    let number = bar.number;
    let length = (bar.beat_ticks() * bar.beats()).max(1) as f32;
    let light = if playing { look.playing.clone() } else { "transparent".to_owned() };
    let height = gesture::ROW_H + if words_row { gesture::WORDS_H } else { 0.0 };
    let passes = bar.plays.len();
    let mut badges = Vec::new();
    if let Some(key) = &bar.key {
        badges.push(format!("Key {key}"));
    }
    if let Some(bpm) = bar.tempo {
        badges.push(format!("{bpm:.0} bpm"));
    }
    if bar.meter_change {
        badges.push(format!("{}/{}", bar.meter.0, bar.meter.1));
    }
    if passes > 1 {
        badges.push(format!("×{passes}"));
    }
    let badges = badges.join("  ");
    let typed_here = match &typing {
        Some((Typing::Chord { bar: b, beat }, text)) if *b == number => Some((*beat, text.clone())),
        _ => None,
    };
    let words_typed = match &typing {
        Some((Typing::Words { bar: b }, text)) if *b == number => Some(text.clone()),
        Some((Typing::Key { bar: b }, text)) if *b == number => Some(format!("Key: {text}")),
        _ => None,
    };
    let beats = bar.beats();
    let lyric = bar.lyric.clone().unwrap_or_default();
    let seek_bar = bar.clone();
    let chords = bar.slots.iter().filter_map(|slot| {
        let left = slot.at as f32 / length * 100.0;
        let beat = gesture::beat_of(&bar, slot.at);
        match &slot.kind {
            SlotKind::Chord { symbol, pushed } => {
                let mark = if *pushed { "ʼ" } else { "" };
                Some(rsx! {
                    div {
                        key: "{slot.at}",
                        "data-chord-beat": "{beat}",
                        "data-chord": "{symbol}",
                        "data-pushed": "{pushed}",
                        style: "position:absolute; left:{left}%; top:14px; padding-left:4px; font-size:17px; font-weight:700; white-space:nowrap; pointer-events:none;",
                        "{mark}{symbol}"
                    }
                })
            }
            SlotKind::Rest => Some(rsx! {
                div {
                    key: "{slot.at}",
                    "data-rest-beat": "{beat}",
                    style: "position:absolute; left:calc({left}% + 6px); top:24px; width:12px; height:6px; background:{look.ink}; pointer-events:none;",
                }
            }),
            SlotKind::Hold => None,
        }
    });
    rsx! {
        div {
            "data-chart-bar": "{number}",
            "data-playing": "{playing}",
            style: "position:relative; width:{width_pct}%; height:{height}px; box-sizing:border-box; border-left:1px solid {look.rule}; background:{light};",
            div { style: "position:absolute; left:4px; top:1px; font-size:9px; color:{look.faint};", "{number}" }
            if !badges.is_empty() {
                div { "data-bar-badges": "", style: "position:absolute; right:4px; top:1px; font-size:10px; color:{look.change};", "{badges}" }
            }
            // The beats: each a place to press, slashed.
            div {
                style: "position:absolute; left:0; right:0; top:12px; height:{gesture::ROW_H - 12.0}px; display:flex; flex-direction:row;",
                for beat in 1..=beats {
                    div {
                        key: "{beat}",
                        "data-beat": "{beat}",
                        "data-selected": "{picked == Some(beat)}",
                        style: "flex:1; position:relative; border:1px solid {beat_edge(picked == Some(beat), &look)}; box-sizing:border-box;",
                        onclick: {
                            let seek_bar = seek_bar.clone();
                            move |_| {
                                onpick.call(beat);
                                if let Some(at) = gesture::seek(&seek_bar, playhead) {
                                    onseek.call(at);
                                }
                            }
                        },
                        ondoubleclick: move |_| ontype.call(Typing::Chord { bar: number, beat }),
                        div { style: "position:absolute; left:6px; bottom:6px; font-size:14px; color:{look.faint};", "/" }
                        if let Some((at, text)) = typed_here.as_ref().filter(|(at, _)| *at == beat) {
                            div { key: "{at}", style: "position:absolute; left:2px; top:1px; background:{look.accent}; color:#000; padding:0 3px; font-size:15px; font-weight:700;", "{text}|" }
                        }
                    }
                }
            }
            {chords}
            if words_row {
                div {
                    "data-lyric": "",
                    style: "position:absolute; left:2px; right:2px; top:{gesture::ROW_H}px; height:{gesture::WORDS_H}px; padding-left:4px; font-size:12px; font-style:italic; color:{look.ink}; white-space:nowrap; overflow:hidden; box-sizing:border-box;",
                    ondoubleclick: {
                        let lyric = lyric.clone();
                        move |_| onwords.call((Typing::Words { bar: number }, lyric.clone()))
                    },
                    match words_typed.clone() {
                        Some(text) => rsx! { span { style: "background:{look.accent}; color:#000; padding:0 2px;", "{text}|" } },
                        None => rsx! { "{lyric}" },
                    }
                }
            } else if let Some(text) = words_typed {
                div { style: "position:absolute; left:4px; top:{gesture::ROW_H - 16.0}px; background:{look.accent}; color:#000; padding:0 2px; font-size:12px;", "{text}|" }
            }
        }
    }
}

/// A beat's edge: the accent when it's picked.
fn beat_edge(picked: bool, look: &ChartLook) -> String {
    if picked { look.accent.clone() } else { "transparent".to_owned() }
}
