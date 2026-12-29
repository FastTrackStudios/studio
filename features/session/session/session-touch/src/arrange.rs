//! The arrangement to look at and move through: the lanes scrolled with a
//! finger and zoomed with two, the sections along the top to jump to, the
//! playhead followed until a finger moves it away. Nothing here edits, and
//! only a finger that is put down and lifted where it was goes to a place.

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
use crate::mix::colour_of;
use crate::{Touch, places, play};

/// A lane's height, px.
const LANE: f64 = 62.0;
/// The ruler's: sections, and the bars and markers under them.
const RULER: f64 = 84.0;
/// Lanes that moved under a finger this short a while ago, ms, are only
/// stopped by a press.
const REST_MS: f64 = 200.0;
/// A marker's name is this wide at least, px, however close the next is.
const MARK: f64 = 30.0;
/// And this wide at most.
const NAME: f64 = 220.0;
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
    /// A shut group's colour, under all that's drawn as it: the items' own
    /// are their edges.
    pub ground: Option<String>,
    pub blocks: Vec<Block>,
}

impl Lane {
    fn ground_style(&self) -> String {
        self.ground.as_ref().map_or_else(String::new, |ground| format!(" --g:{ground};"))
    }
}

/// An item, as its lane draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub start: f64,
    pub length: f64,
    pub colour: String,
    pub muted: bool,
    /// The recordings it stands for: its own, and those drawn as one with it.
    pub waves: Vec<Heard>,
}

/// A [`Wave`] shared by whoever draws it: each step of two fingers asks for
/// all in sight anew, and compares them with those drawn.
#[derive(Debug, Clone)]
pub struct Heard(Rc<Wave>);

impl From<Wave> for Heard {
    fn from(wave: Wave) -> Heard {
        Heard(Rc::new(wave))
    }
}

impl std::ops::Deref for Heard {
    type Target = Wave;

    fn deref(&self) -> &Wave {
        &self.0
    }
}

impl PartialEq for Heard {
    fn eq(&self, other: &Heard) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

/// A recording as an item plays it.
#[derive(Debug, Clone, PartialEq)]
pub struct Wave {
    pub media: MediaId,
    pub start: f64,
    pub length: f64,
    pub muted: bool,
    /// It plays its recording again past its end.
    looped: bool,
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
            looped: item.loop_source,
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
        timeline_lanes::waveform::columns(&peaks, (&wave.warp, wave.looped), into, step, &mut one);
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
                colour: colour_of(item.color.or(colour)),
                muted: item.muted,
                waves: Wave::of(item).map(Heard::from).into_iter().collect(),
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
        let is_shut = folders.contains(&track).then(|| shut.contains(&track));
        lanes.push(Lane {
            track,
            name: strip.name.clone(),
            depth: strip.depth,
            shut: is_shut,
            ground: (is_shut == Some(true)).then(|| colour_of(strip.color)),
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

/// Two fingers on the lanes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pinch {
    /// How far apart they were put down, px, and the zoom then.
    apart: f64,
    zoom: f64,
    /// The place between them, seconds: it stays between them.
    seconds: f64,
}

impl Pinch {
    /// `apart` px, `middle` px across a page scrolled to `left` at `zoom`.
    pub fn begin(apart: f64, middle: f64, left: f64, zoom: f64) -> Pinch {
        Pinch {
            apart: apart.max(1.0),
            zoom,
            seconds: (left + middle) / zoom,
        }
    }

    /// The zoom, and where the page is scrolled to, with them `apart` about
    /// `middle` now.
    pub fn to(self, apart: f64, middle: f64, least: f64) -> (f64, f64) {
        let zoom = zoomed(self.zoom, apart.max(1.0) / self.apart, least);
        (zoom, (self.seconds * zoom - middle).max(0.0))
    }
}

/// Whether a press at `now` goes to the place under it: the lanes last moved
/// at `moved`, ms, and one that stops them does nothing else.
pub fn is_tap(now: f64, moved: f64) -> bool {
    now - moved > REST_MS
}

/// The markers with `from` to `to` seconds in sight, and the room each has
/// before the next, px.
pub fn flags(project: &ProjectState, from: f64, to: f64, zoom: f64) -> Vec<(Marker, f64)> {
    let mut all = project.marks.markers().to_vec();
    all.sort_by(|a, b| a.at.total_cmp(&b.at));
    let next: Vec<f64> = all.iter().skip(1).map(|mark| mark.at).chain([f64::INFINITY]).collect();
    all.into_iter()
        .zip(next)
        .filter(|(mark, _)| (from..to).contains(&mark.at))
        .map(|(mark, next)| {
            let room = ((next - mark.at) * zoom - 2.0).clamp(MARK, NAME);
            (mark, room)
        })
        .collect()
}

/// What of the page stands while another is looked at.
#[derive(Clone, Copy, PartialEq)]
pub struct Kept {
    zoom: Signal<Option<f64>>,
    /// The groups shut, of the song they're of.
    shut: Signal<Option<(usize, BTreeSet<TrackId>)>>,
}

pub fn use_kept() -> Kept {
    Kept {
        zoom: use_signal(|| None),
        shut: use_signal(|| None),
    }
}

#[component]
pub fn ArrangePage(width: f64) -> Element {
    let touch = use_context::<Touch>();
    let place = use_context::<play::Place>();
    let mut kept = use_context::<Kept>();
    let end = use_memo(move || touch.project.read().end().max(1.0));
    let least = use_memo(use_reactive!(|width| width / (end() * 1.02)));
    let mut zoom = use_signal(|| zoomed(kept.zoom.peek().unwrap_or(least.peek().max(8.0)), 1.0, *least.peek()));
    let mut left = use_signal(|| 0.0_f64);
    let mut top = use_signal(|| 0.0_f64);
    let mut follow = use_signal(|| true);
    let mut pinch = use_signal(|| None::<Pinch>);
    let mut page = use_signal(|| None::<Rc<MountedData>>);
    // Where the lanes begin across the window, px.
    let mut origin = use_signal(|| 0.0_f64);
    // When a finger last moved the lanes, ms, and where the page itself did.
    let mut moved = use_signal(|| f64::NEG_INFINITY);
    let mut own = use_signal(|| 0.0_f64);
    let mut shut = use_signal(|| {
        let song = *touch.song.peek();
        let kept = kept.shut.peek().clone().filter(|(of, _)| *of == song);
        kept.map_or_else(|| shut_at_first(&touch.project.peek()), |(_, shut)| shut)
    });
    let drawn = use_memo(move || lanes(&touch.project.read(), &shut.read()));
    // Scrolled by the page itself, not a finger.
    let mut scroll = move |to: f64| {
        let to = to.max(0.0);
        own.set(to);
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
    // Played: it's what is looked at.
    use_effect(move || {
        if (touch.playing)() {
            follow.set(true);
        }
    });
    // The page is as wide as its new zoom before it's scrolled there.
    let mut wants = use_signal(|| None::<f64>);
    use_effect(move || {
        zoom.read();
        let to = *wants.peek();
        if let Some(to) = to {
            wants.set(None);
            scroll(to);
        }
    });
    let mut show = move |(next, to): (f64, f64)| {
        left.set(to);
        if *zoom.peek() == next {
            scroll(to);
        } else {
            wants.set(Some(to));
            zoom.set(next);
            kept.zoom.set(Some(next));
        }
    };
    // Zoomed about `middle` px across the page.
    let mut zoom_at = move |by: f64, middle: f64| {
        follow.set(false);
        let held = Pinch::begin(1.0, middle, *left.peek(), *zoom.peek());
        show(held.to(by, middle, *least.peek()));
    };
    // A press goes to `seconds`, unless it only stopped the lanes.
    let mut go = move |seconds: f64| {
        if is_tap((touch.now_ms)(), *moved.peek()) {
            follow.set(true);
            touch.run.call(TransportAction::Seek { seconds }.into());
        }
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
    let marks = flags(&touch.project.read(), from, to, z);
    let whole = z <= least() * 1.001;
    let tall = RULER + LANE * lanes.len() as f64 + 76.0;
    let across = (end() * z).max(width);
    rsx! {
        div {
            class: "st-arr",
            "data-touch-arrangement": "{lanes.len()}",
            onmounted: move |event| {
                let lanes = event.data();
                page.set(Some(lanes.clone()));
                spawn(async move {
                    if let Ok(at) = lanes.get_client_rect().await {
                        origin.set(at.origin.x);
                    }
                });
            },
            onscroll: move |event| {
                let across = event.scroll_left();
                let by_hand = (across - *own.peek()).abs() > 1.5 && across != *left.peek();
                if by_hand && pinch.peek().is_none() && *follow.peek() {
                    follow.set(false);
                }
                if by_hand || event.scroll_top() != *top.peek() {
                    moved.set((touch.now_ms)());
                }
                left.set(across);
                top.set(event.scroll_top());
            },
            ontouchmove: move |event: TouchEvent| {
                let touches = event.touches();
                let [a, b] = touches.as_slice() else { return };
                // The page's own zoom and scroll stand back.
                event.prevent_default();
                moved.set((touch.now_ms)());
                let (a, b) = (a.client_coordinates(), b.client_coordinates());
                let (apart, middle) = ((a - b).length(), (a.x + b.x) / 2.0 - *origin.peek());
                let began = *pinch.peek();
                match began {
                    None => {
                        follow.set(false);
                        pinch.set(Some(Pinch::begin(apart, middle, *left.peek(), *zoom.peek())));
                    }
                    Some(began) => show(began.to(apart, middle, *least.peek())),
                }
            },
            ontouchend: move |event: TouchEvent| {
                if pinch.peek().is_some() && event.touches().len() < 2 {
                    moved.set((touch.now_ms)());
                    pinch.set(None);
                }
            },
            ontouchcancel: move |_| pinch.set(None),
            onwheel: move |event| {
                // A laptop's pinch is a wheel with Control.
                if event.modifiers().ctrl() {
                    event.prevent_default();
                    let by = (-event.delta().strip_units().y / 200.0).exp();
                    zoom_at(by, event.client_coordinates().x - *origin.peek());
                }
            },
            onclick: move |event| {
                let seconds = (event.client_coordinates().x - *origin.peek() + *left.peek()) / *zoom.peek();
                go(seconds.min(*end.peek()).max(0.0));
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
                                if is_tap((touch.now_ms)(), *moved.peek()) {
                                    follow.set(true);
                                    play::jump(touch, &place.song.peek(), n);
                                }
                            },
                            "{section.name}"
                        }
                    }
                    for (bar, seconds) in ticks(&touch.project.read(), from, to, z) {
                        span { key: "t{bar}", class: "tick num", style: "left:{seconds * z}px;", "{bar}" }
                    }
                    for (mark, room) in marks {
                        button {
                            key: "m{mark.id.0}",
                            class: "mark",
                            "data-touch-marker": "{mark.name}",
                            style: "--c:{places::colour(&mark)}; left:{mark.at * z}px; max-width:{room}px;",
                            onclick: move |event| {
                                event.stop_propagation();
                                go(mark.at);
                            },
                            "{mark.name}"
                        }
                    }
                }
                for (n, lane) in lanes.iter().enumerate() {
                    div { key: "{lane.track.0}", class: "st-lane", "data-touch-lane": "{lane.name}", style: "top:{RULER + LANE * n as f64}px; height:{LANE}px;{lane.ground_style()}",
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
                                        kept.shut.set(Some((*touch.song.peek(), shut.clone())));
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
            places::Flag {}
            if !follow() {
                button { "data-touch": "follow", aria_label: "Go to the playhead and follow it", onclick: move |_| follow.set(true), Icon { name: I::Follow, size: 22 } }
            }
            // Two fingers do this; a mouse has none.
            button { class: "mouse", "data-touch": "zoom-out", aria_label: "Zoom out", onclick: move |_| zoom_at(1.0 / 1.6, width / 2.0), Icon { name: I::Less, size: 22 } }
            button { class: "mouse", "data-touch": "zoom-in", aria_label: "Zoom in", onclick: move |_| zoom_at(1.6, width / 2.0), Icon { name: I::More, size: 22 } }
            button {
                "data-touch": "whole",
                aria_label: "The whole song",
                aria_pressed: "{whole}",
                onclick: move |_| {
                    if whole {
                        let at = *touch.playhead.peek() * 8.0 - width * 0.15;
                        show((zoomed(8.0, 1.0, *least.peek()), at.max(0.0)));
                    } else {
                        show((*least.peek(), 0.0));
                    }
                },
                Icon { name: I::Whole, size: 22 }
            }
        }
    }
}

/// What of `block` is in sight, `from` to `to` seconds, as its waveform.
#[component]
fn Waveform(block: Block, from: f64, to: f64, zoom: f64, shapes: Shapes) -> Element {
    // This alone is drawn again when more is known.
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
