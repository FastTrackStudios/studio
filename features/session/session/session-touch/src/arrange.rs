//! The arrangement to look at and move through: the lanes scrolled with a
//! finger and zoomed with two, the sections along the top to jump to, the
//! playhead followed until the finger moves it away. No editing.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;

use audio_item::{AudioItem, warp::Warp};
use dioxus::html::geometry::PixelsVector2D;
use dioxus::prelude::*;
use marker::Marker;
use media::{MediaId, MediaPeaks};
use mixer_view_model::strips;
use project::ProjectState;
use time::Seconds;
use timeline_view_model::level::Level;
use track::TrackId;
use transport::TransportAction;

use crate::icon::{I, Icon};
use crate::{Strip, Touch, play};

/// A lane's height, px.
const LANE: f64 = 62.0;
/// The ruler's: sections, and the bars and markers under them.
const RULER: f64 = 64.0;
/// Px a second, from a long set's song across a phone to a beat a thumb wide.
const ZOOM: (f64, f64) = (1.0, 400.0);
/// A tick no closer to the next than this, px.
const TICK: f64 = 56.0;
/// A waveform's points are this far apart, px.
const POINT: f64 = 3.0;
/// The room a waveform has in its lane, px: an item's height.
const TALL: f64 = LANE - 4.0;
/// Lanes this far under the top of what's in sight still show theirs, px:
/// more than a tablet is tall.
const DEEP: f64 = 1_400.0;
/// Songs of more tracks than this open with their groups shut.
const SHUT_OVER: usize = 16;

/// One lane: a track, or a group shut with what's in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    pub track: TrackId,
    pub name: String,
    pub depth: u32,
    /// A group: whether it's shut.
    pub shut: Option<bool>,
    pub blocks: Vec<Block>,
}

/// An item, as its lane draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub start: f64,
    pub length: f64,
    pub colour: String,
    pub muted: bool,
    /// The recordings it stands for: its own, and those drawn as one with it.
    pub waves: Vec<Wave>,
}

/// A recording as an item plays it.
#[derive(Debug, Clone, PartialEq)]
pub struct Wave {
    pub media: MediaId,
    pub start: f64,
    pub length: f64,
    pub muted: bool,
    warp: Warp,
    level: Level,
}

impl Wave {
    fn of(item: &item::Item) -> Option<Wave> {
        let audio = AudioItem::from_data(&item.data).filter(|_| item.kind == audio_item::KIND)?;
        Some(Wave {
            media: audio.source,
            start: item.position,
            length: item.length,
            muted: item.muted,
            warp: Warp::of(item),
            level: Level::of(item, Some(audio.gain)),
        })
    }
}

/// What the recordings look like: the host's, asked for as they're drawn.
#[derive(Clone, Copy, PartialEq)]
pub struct Shapes {
    pub of: Callback<MediaId, Option<Arc<MediaPeaks>>>,
    /// Counts up as more are known.
    pub version: ReadSignal<u64>,
}

/// The loudest of `block`'s recordings (0 to 1) in each of `points` steps of
/// `step` seconds from `from`; empty while none is known.
pub fn shape(block: &Block, from: f64, step: f64, points: usize, peaks: impl Fn(&MediaId) -> Option<Arc<MediaPeaks>>) -> Vec<f32> {
    let mut loudest = Vec::new();
    let mut one = Vec::new();
    for wave in block.waves.iter().filter(|wave| !wave.muted || block.muted) {
        // The steps within it: none before it starts or after it ends.
        let first = ((wave.start - from) / step).ceil().max(0.0) as usize;
        let last = ((wave.start + wave.length - from) / step).floor().max(0.0) as usize;
        let Some(count) = last.min(points).checked_sub(first).filter(|count| *count > 0) else {
            continue;
        };
        let Some(peaks) = peaks(&wave.media) else { continue };
        let into = from + first as f64 * step - wave.start;
        one.clear();
        one.resize(count, 0.0);
        timeline_lanes::waveform::columns(&peaks, &wave.warp, into, step, &mut one);
        loudest.resize(points, 0.0_f32);
        for (n, (all, here)) in loudest[first..].iter_mut().zip(&one).enumerate() {
            let level = wave.level.at(into + (n as f64 + 0.5) * step, wave.length).abs() as f32;
            *all = all.max((here * level).min(1.0));
        }
    }
    loudest
}

/// `loudest` as a path mirrored about its middle, a point every [`POINT`] px.
fn outline(loudest: &[f32]) -> String {
    let middle = TALL / 2.0;
    // Never thinner than a line: silence is seen to be silence.
    let half = |loud: f32| (f64::from(loud) * (middle - 2.0)).max(0.5);
    let mut path = String::with_capacity(loudest.len() * 24);
    let over = loudest.iter().enumerate().map(|(n, loud)| (n, middle - half(*loud)));
    let under = loudest.iter().enumerate().rev().map(|(n, loud)| (n, middle + half(*loud)));
    for (k, (n, y)) in over.chain(under).enumerate() {
        let step = if k == 0 { 'M' } else { 'L' };
        write!(path, "{step}{:.0} {y:.1}", n as f64 * POINT).expect("a string takes it");
    }
    path.push('Z');
    path
}

/// Every group in `project`.
fn groups(project: &ProjectState) -> BTreeSet<TrackId> {
    project.tracks.all().iter().filter_map(|track| track.parent).collect()
}

/// The groups shut as the page opens: all of a big song's, none of a small one's.
pub fn shut_at_first(project: &ProjectState) -> BTreeSet<TrackId> {
    if project.tracks.len() > SHUT_OVER {
        groups(project)
    } else {
        BTreeSet::new()
    }
}

/// The lanes, the tracks in a shut group drawn as that group's.
pub fn lanes(project: &ProjectState, shut: &BTreeSet<TrackId>) -> Vec<Lane> {
    let folders = groups(project);
    let hidden = |track: TrackId| {
        shut.iter()
            .any(|folder| project.tracks.is_within(track, *folder) && track != *folder)
    };
    let blocks = |track: TrackId, colour: Option<u32>| {
        project
            .items
            .on(track)
            .map(move |item| Block {
                start: item.position,
                length: item.length,
                colour: format!("#{:06x}", item.color.or(colour).unwrap_or(0x4d_6f94) & 0xff_ffff),
                muted: item.muted,
                waves: Wave::of(item).into_iter().collect(),
            })
            .collect::<Vec<_>>()
    };
    let mut lanes: Vec<Lane> = Vec::new();
    for strip in strips(project, None).iter().filter(|strip| !strip.hidden_in_arrangement) {
        let mixer::StripId::Track(track) = strip.id else { continue };
        let here = blocks(track, strip.color);
        if hidden(track) {
            // Its outermost shut group is the last lane drawn.
            if let Some(group) = lanes.last_mut() {
                group.blocks.extend(here);
            }
            continue;
        }
        lanes.push(Lane {
            track,
            name: strip.name.clone(),
            depth: strip.depth,
            shut: folders.contains(&track).then(|| shut.contains(&track)),
            blocks: here,
        });
    }
    lanes
}

/// The blocks to draw with `from` to `to` seconds in sight at `zoom` px a
/// second: only those, and those that would touch on screen as one.
pub fn in_sight(blocks: &[Block], from: f64, to: f64, zoom: f64) -> Vec<Block> {
    let mut seen: Vec<Block> = blocks
        .iter()
        .filter(|block| block.start < to && block.start + block.length > from)
        .cloned()
        .collect();
    seen.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut drawn: Vec<Block> = Vec::new();
    for mut block in seen {
        match drawn.last_mut() {
            // Narrower than a finger could tell apart: one block.
            Some(last) if (block.start - last.start) * zoom < 3.0 || block.start + block.length <= last.start + last.length => {
                last.length = last.length.max(block.start + block.length - last.start);
                last.muted &= block.muted;
                last.waves.append(&mut block.waves);
            }
            _ => drawn.push(block),
        }
    }
    drawn
}

/// The bar lines in sight: each bar's number and seconds, every 1, 2, 4, 8… bars.
pub fn ticks(project: &ProjectState, from: f64, to: f64, zoom: f64) -> Vec<(i32, f64)> {
    let tempo = &project.tempo;
    let first = tempo.bar_at(Seconds(from.max(0.0))).bar;
    let at = |bar: i32| {
        tempo
            .seconds_at_bar(tempo_map::BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0
    };
    let bar = (at(first + 1) - at(first)).max(1e-3) * zoom;
    let mut every = 1;
    while f64::from(every) * bar < TICK && every < 1024 {
        every *= 2;
    }
    let start = (first - 1).div_euclid(every) * every + 1;
    (0..)
        .map(|n| start + n * every)
        .map(|bar| (bar, at(bar)))
        .take_while(|(_, seconds)| *seconds < to)
        .collect()
}

/// `zoom` times `by`, within what the page shows; `least` fits the song.
pub fn zoomed(zoom: f64, by: f64, least: f64) -> f64 {
    (zoom * by).clamp(least.max(ZOOM.0).min(ZOOM.1), ZOOM.1)
}

fn mark_colour(mark: &Marker) -> String {
    format!("#{:06x}", mark.color.unwrap_or(0xf4_c352) & 0xff_ffff)
}

fn markers(project: &ProjectState) -> Vec<Marker> {
    project.marks.markers().to_vec()
}

#[component]
pub fn ArrangePage(width: f64) -> Element {
    let touch = use_context::<Touch>();
    let place = use_context::<play::Place>();
    let end = use_memo(move || touch.project.read().end().max(1.0));
    let least = use_memo(use_reactive!(|width| width / (end() * 1.02)));
    let mut zoom = use_signal(|| zoomed(least.peek().max(8.0), 1.0, *least.peek()));
    let mut left = use_signal(|| 0.0_f64);
    let mut follow = use_signal(|| true);
    let mut pinch = use_signal(|| None::<(f64, f64)>);
    let mut page = use_signal(|| None::<Rc<MountedData>>);
    let mut shut = use_signal(|| shut_at_first(&touch.project.peek()));
    let mut top = use_signal(|| 0.0_f64);
    let drawn = use_memo(move || lanes(&touch.project.read(), &shut.read()));
    let marks = use_memo(move || markers(&touch.project.read()));
    // Scrolled by the page itself, not a finger.
    let scroll = move |to: f64| {
        let to = to.max(0.0);
        if let Some(page) = page.peek().clone() {
            let top = *top.peek();
            spawn(async move {
                let _ = page.scroll(PixelsVector2D::new(to, top), ScrollBehavior::Instant).await;
            });
        }
    };
    // Where the playhead is on screen, turned over like a page.
    use_effect(move || {
        let x = (touch.playhead)() * zoom();
        if follow() {
            let seen = x - *left.peek();
            if seen < 0.0 || seen > width * 0.85 {
                scroll(x - width * 0.15);
            }
        }
    });
    // Zoomed about the middle of the page.
    let mut set_zoom = move |by: f64| {
        let was = *zoom.peek();
        let next = zoomed(was, by, *least.peek());
        let middle = (*left.peek() + width / 2.0) / was;
        zoom.set(next);
        let to = (middle * next - width / 2.0).max(0.0);
        left.set(to);
        scroll(to);
    };
    // Drawn half a page either side of what's in sight; told in half pages.
    let half = width / 2.0;
    let at = use_memo(move || (left() / half).floor() * half);
    let z = zoom();
    let (from, to) = ((at() - half) / z, (at() + width + 2.0 * half) / z);
    let song = place.song.read();
    let lanes = drawn.read();
    // Only the lanes in sight, told in lanes: the rest aren't asked for.
    let high = use_memo(move || (top() / LANE).floor() * LANE);
    let shows = |n: usize| {
        let y = LANE * n as f64 - high();
        (-LANE..DEEP).contains(&y)
    };
    if let Some(shapes) = touch.shapes {
        shapes.version.read();
    }
    let tall = RULER + LANE * lanes.len() as f64 + 88.0;
    let across = (end() * z).max(width);
    rsx! {
        Strip {}
        div {
            class: "st-arr",
            "data-touch-arrangement": "{lanes.len()}",
            onmounted: move |event| page.set(Some(event.data())),
            onscroll: move |event| {
                left.set(event.scroll_left());
                top.set(event.scroll_top());
            },
            ontouchmove: move |event: TouchEvent| {
                let touches = event.touches();
                let [a, b] = touches.as_slice() else {
                    // One finger scrolls it away from the playhead.
                    if *follow.peek() {
                        follow.set(false);
                    }
                    return;
                };
                let apart = (a.client_coordinates() - b.client_coordinates()).length().max(1.0);
                let began = *pinch.peek();
                match began {
                    None => pinch.set(Some((apart, *zoom.peek()))),
                    Some((began, was)) => {
                        let by = was * apart / began / *zoom.peek();
                        set_zoom(by);
                    }
                }
            },
            ontouchend: move |_| pinch.set(None),
            ontouchcancel: move |_| pinch.set(None),
            onwheel: move |_| follow.set(false),
            onclick: move |event| {
                let seconds = (event.client_coordinates().x + *left.peek()) / *zoom.peek();
                touch.run.call(TransportAction::Seek { seconds: seconds.min(*end.peek()).max(0.0) }.into());
            },
            div { class: "st-canvas", style: "width:{across}px; height:{tall}px;",
                div { class: "st-ruler",
                    for (n, section) in song.sections.iter().enumerate().filter(|(_, section)| section.start < to && section.end > from) {
                        button {
                            key: "s{n}",
                            "data-touch-section": "{section.name}",
                            style: "--c:{section.colour}; left:{section.start * z}px; width:{(section.end - section.start) * z}px;",
                            onclick: move |event| {
                                event.stop_propagation();
                                play::jump(touch, &place.song.peek(), n);
                            },
                            "{section.name}"
                        }
                    }
                    for (bar, seconds) in ticks(&touch.project.read(), from, to, z) {
                        span { key: "t{bar}", class: "tick num", style: "left:{seconds * z}px;", "{bar}" }
                    }
                    for mark in marks.read().iter().filter(|mark| mark.at < to && mark.at >= from).cloned() {
                        button {
                            key: "m{mark.id.0}",
                            class: "mark",
                            "data-touch-marker": "{mark.name}",
                            style: "--c:{mark_colour(&mark)}; left:{mark.at * z}px;",
                            onclick: move |event| {
                                event.stop_propagation();
                                touch.run.call(TransportAction::Seek { seconds: mark.at }.into());
                            },
                            "{mark.name}"
                        }
                    }
                }
                for (n, lane) in lanes.iter().enumerate() {
                    div { key: "{lane.track.0}", class: "st-lane", "data-touch-lane": "{lane.name}", style: "top:{RULER + LANE * n as f64}px; height:{LANE}px;",
                        for (k, block) in in_sight(&lane.blocks, from, to, z).into_iter().enumerate() {
                            span {
                                key: "{k}",
                                class: if block.muted { "st-item muted" } else { "st-item" },
                                style: "--c:{block.colour}; left:{block.start * z}px; width:{(block.length * z - 1.0).max(2.0)}px;",
                                if let Some(shapes) = touch.shapes.filter(|_| shows(n)) {
                                    Waveform { block: block.clone(), from, to, zoom: z, shapes }
                                }
                            }
                        }
                        if let Some(is_shut) = lane.shut {
                            button {
                                class: "nm group",
                                style: "margin-left:{4 + 12 * lane.depth.min(4)}px;",
                                aria_expanded: "{!is_shut}",
                                onclick: {
                                    let track = lane.track;
                                    move |event: MouseEvent| {
                                        event.stop_propagation();
                                        let mut shut = shut.write();
                                        if !shut.remove(&track) {
                                            shut.insert(track);
                                        }
                                    }
                                },
                                span { class: if is_shut { "turn" } else { "turn open" }, Icon { name: I::Into, size: 18 } }
                                span { "{lane.name}" }
                            }
                        } else {
                            span { class: "nm", style: "margin-left:{4 + 12 * lane.depth.min(4)}px;", span { "{lane.name}" } }
                        }
                    }
                }
                Playhead { zoom }
            }
        }
        div { class: "st-zoom",
            button { "data-touch": "follow", aria_label: "Follow the playhead", aria_pressed: "{follow}", onclick: move |_| follow.toggle(), Icon { name: I::Follow, size: 22 } }
            button { "data-touch": "zoom-out", aria_label: "Zoom out", onclick: move |_| set_zoom(1.0 / 1.6), Icon { name: I::Less, size: 22 } }
            button { "data-touch": "zoom-in", aria_label: "Zoom in", onclick: move |_| set_zoom(1.6), Icon { name: I::More, size: 22 } }
        }
    }
}

/// What of `block` is in sight, `from` to `to` seconds, as its waveform.
#[component]
fn Waveform(block: Block, from: f64, to: f64, zoom: f64, shapes: Shapes) -> Element {
    // Read here too: this one is drawn again when more is known.
    shapes.version.read();
    let step = POINT / zoom;
    // The points stand still in the item as the page moves.
    let skipped = ((from - block.start) / step).floor().max(0.0);
    let first = block.start + skipped * step;
    let until = to.min(block.start + block.length);
    let points = ((until - first) / step).ceil().max(0.0) as usize;
    let loudest = shape(&block, first, step, points, |media| shapes.of.call(media.clone()));
    if loudest.len() < 2 {
        return rsx! {};
    }
    let wide = loudest.len() as f64 * POINT;
    rsx! {
        svg {
            "data-touch-wave": "{loudest.len()}",
            style: "left:{skipped * POINT}px;",
            width: "{wide}",
            height: "{TALL}",
            view_box: "0 0 {wide} {TALL}",
            path { d: outline(&loudest), fill: "#fff", fill_opacity: "0.6" }
        }
    }
}

/// The playhead: the one thing here that moves each frame.
#[component]
fn Playhead(zoom: ReadSignal<f64>) -> Element {
    let touch = use_context::<Touch>();
    let x = (touch.playhead)() * zoom();
    rsx! { div { class: "st-head-line", "data-touch-playhead": "", style: "transform:translateX({x}px)" } }
}
