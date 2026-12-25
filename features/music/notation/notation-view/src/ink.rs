//! A person's own marks over the engraved page (`annotations`): where each
//! is on this engraving, and the layer a pen, a highlighter, an eraser or
//! words are put down with.
//!
//! A mark is held to its bar's box, so it's placed again on every engraving
//! ([`placed`]); a stroke belongs to the bar it starts nearest, and runs as
//! far beside it as it was drawn.

use std::hash::{Hash as _, Hasher as _};

use annotations::{Anchor, AnnotationAction, Annotations, Colour, Kind, MOST_LETTERS, MOST_POINTS, Mark, Point};
use chart::ChartPage;
use dioxus::prelude::*;
use tool::{Geometry, Rect};

use crate::gesture::pointer_at;

/// What a press on the page does while marks are being made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Nib {
    #[default]
    Pen,
    Highlighter,
    Words,
    Eraser,
}

/// How marks are being made: with what, and in which colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pen {
    pub nib: Nib,
    pub colour: Colour,
}

/// A mark where it lies on this engraving, view pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub id: u64,
    pub colour: Colour,
    pub points: Vec<(f64, f64)>,
    /// Its bar's staff height: what its line and letters are sized by.
    pub staff: f64,
    pub words: Option<String>,
    pub wide: bool,
}

/// A stroke's points closer than this, pixels, are one.
const STEP: f64 = 1.5;
/// How far from a line an eraser still rubs it out, pixels.
const RUBS_WITHIN: f64 = 10.0;

/// CSS of `colour`: read on white paper.
#[must_use]
pub fn css(colour: Colour) -> &'static str {
    match colour {
        Colour::Red => "#DC2626",
        Colour::Blue => "#2563EB",
        Colour::Green => "#15803D",
        Colour::Orange => "#EA7A0C",
        Colour::Black => "#111114",
    }
}

/// The box on this engraving of the bar `on` names. None: the chart has no
/// such section any more, or it's shorter.
fn box_of(page: &ChartPage, geometry: &Geometry, on: &Anchor) -> Option<Rect> {
    let section = page.sections.iter().find(|section| section.name == on.section)?;
    let bar = section.bars.get(usize::try_from(on.bar).ok()?.checked_sub(1)?)?;
    Some(geometry.get(&format!("bar:{}", bar.number))?.rect)
}

/// The anchor of bar `number`.
fn anchor_of(page: &ChartPage, number: u32) -> Option<Anchor> {
    page.sections.iter().find_map(|section| {
        let at = section.bars.iter().position(|bar| bar.number == number)?;
        Some(Anchor {
            section: section.name.clone(),
            bar: u32::try_from(at).ok()? + 1,
        })
    })
}

/// Every mark whose bar is on the page, where it lies.
#[must_use]
pub fn placed(annotations: &Annotations, page: &ChartPage, geometry: &Geometry) -> Vec<Placed> {
    let place = |mark: &Mark| {
        let bar = box_of(page, geometry, &mark.on)?;
        let points = mark
            .kind
            .points()
            .iter()
            .map(|point| (bar.x + f64::from(point.across) * bar.w, bar.y + f64::from(point.down) * bar.h));
        let words = if let Kind::Words { words, .. } = &mark.kind {
            Some(words.clone())
        } else {
            None
        };
        Some(Placed {
            id: mark.id,
            colour: mark.colour,
            points: points.collect(),
            staff: bar.h,
            words,
            wide: matches!(mark.kind, Kind::Highlight { .. }),
        })
    };
    annotations.marks().iter().filter_map(place).collect()
}

/// `drawn` (view pixels) as a mark in `pen`: a stroke, or `words` at its
/// first point. None: nothing drawn, or a page with no bars.
#[must_use]
pub fn mark(page: &ChartPage, geometry: &Geometry, pen: Pen, drawn: &[(f64, f64)], words: Option<&str>) -> Option<Mark> {
    let first = drawn.first()?;
    let (number, _, _) = pointer_at(geometry, tool::Point { x: first.0, y: first.1 })?;
    let bar = geometry.get(&format!("bar:{number}"))?.rect;
    let point = |at: &(f64, f64)| Point {
        across: ((at.0 - bar.x) / bar.w.max(1.0)) as f32,
        down: ((at.1 - bar.y) / bar.h.max(1.0)) as f32,
    };
    let kind = match (words, pen.nib) {
        (Some(words), _) => Kind::Words {
            at: point(first),
            words: words.trim().chars().take(MOST_LETTERS).collect(),
        },
        (None, Nib::Highlighter) => Kind::Highlight {
            points: thinned(drawn).iter().map(point).collect(),
        },
        (None, _) => Kind::Ink {
            points: thinned(drawn).iter().map(point).collect(),
        },
    };
    let on = anchor_of(page, number)?;
    // Told apart from every other mark by when and where it was made.
    let mut hasher = std::hash::DefaultHasher::new();
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|since| since.as_nanos())
        .unwrap_or_default()
        .hash(&mut hasher);
    for (x, y) in drawn {
        (x.to_bits(), y.to_bits()).hash(&mut hasher);
    }
    words.hash(&mut hasher);
    Some(Mark {
        id: hasher.finish(),
        on,
        colour: pen.colour,
        kind,
    })
}

/// `drawn` without the points that say nothing (too close to the last
/// kept), and never more than a mark holds.
fn thinned(drawn: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut kept: Vec<(f64, f64)> = Vec::new();
    for (n, at) in drawn.iter().enumerate() {
        let far = kept.last().is_none_or(|last| (last.0 - at.0).hypot(last.1 - at.1) >= STEP);
        if far || n + 1 == drawn.len() {
            kept.push(*at);
        }
    }
    let every = kept.len().div_ceil(MOST_POINTS).max(1);
    kept.into_iter().step_by(every).collect()
}

/// The mark an eraser at `at` rubs out: the topmost it's on.
#[must_use]
pub fn under(placed: &[Placed], at: (f64, f64)) -> Option<u64> {
    let hit = |mark: &&Placed| match &mark.words {
        Some(words) => {
            let (x, y) = mark.points[0];
            let size = letters(mark.staff);
            let wide = words.chars().count() as f64 * size * 0.6;
            at.0 >= x - RUBS_WITHIN && at.0 <= x + wide + RUBS_WITHIN && at.1 >= y - size && at.1 <= y + size * 0.5
        }
        None => {
            let reach = RUBS_WITHIN + line(mark) / 2.0;
            let near = |pair: &[(f64, f64)]| from_segment(at, pair[0], pair[pair.len() - 1]) <= reach;
            mark.points.windows(2).any(near) || mark.points.first().is_some_and(|point| near(&[*point]))
        }
    };
    placed.iter().rev().find(hit).map(|mark| mark.id)
}

/// How far `at` is from the segment `a` to `b`.
fn from_segment(at: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let along = if length == 0.0 {
        0.0
    } else {
        (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    };
    (at.0 - a.0 - along * dx).hypot(at.1 - a.1 - along * dy)
}

/// How wide a mark's line is drawn.
fn line(mark: &Placed) -> f64 {
    if mark.wide {
        mark.staff * 0.6
    } else {
        (mark.staff * 0.075).max(1.6)
    }
}

/// How big a mark's letters are.
fn letters(staff: f64) -> f64 {
    (staff * 0.55).max(11.0)
}

/// A stroke as an SVG path: through its points' middles, so a hand's line is
/// round; a dot for a tap.
#[must_use]
pub fn path(points: &[(f64, f64)]) -> String {
    let Some(first) = points.first() else { return String::new() };
    let mut out = format!("M{:.1} {:.1}", first.0, first.1);
    for pair in points.windows(2) {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        out.push_str(&format!("Q{ax:.1} {ay:.1} {:.1} {:.1}", (ax + bx) / 2.0, (ay + by) / 2.0));
    }
    let last = points[points.len() - 1];
    out.push_str(&format!("L{:.1} {:.1}", last.0 + if points.len() == 1 { 0.1 } else { 0.0 }, last.1));
    out
}

/// The marks over a page `size` big and, while `pen` is out, the layer that
/// takes every press on it.
#[component]
pub fn InkLayer(
    marks: Vec<Placed>,
    size: (f64, f64),
    pen: Option<Pen>,
    onmark: EventHandler<(Vec<(f64, f64)>, Option<String>)>,
    /// The words' field left by a key: the page takes the keyboard back.
    onleft: EventHandler<()>,
    onact: EventHandler<AnnotationAction>,
) -> Element {
    let mut drawn = use_signal(Vec::<(f64, f64)>::new);
    let mut held = use_signal(|| false);
    // Where words are being typed.
    let mut typing = use_signal(|| None::<(f64, f64)>);
    let mut words = use_signal(String::new);
    // The words typed, put down: Enter, or the field left.
    let put = move || {
        let Some(at) = typing.take() else { return };
        let words = words.take();
        if !words.trim().is_empty() {
            onmark.call((vec![at], Some(words)));
        }
    };
    let let_go = move || {
        held.set(false);
        let line = std::mem::take(&mut *drawn.write());
        if !line.is_empty() {
            onmark.call((line, None));
        }
    };
    // A pen has touched this page: a finger scrolls it from now on, and a
    // resting palm draws nothing.
    let mut stylus = use_signal(|| false);
    let staff = marks.first().map_or(28.0, |mark| mark.staff);
    let now = pen.filter(|_| !drawn.read().is_empty()).map(|pen| Placed {
        id: 0,
        colour: pen.colour,
        points: drawn.read().clone(),
        staff,
        words: None,
        wide: pen.nib == Nib::Highlighter,
    });
    let rubbing = marks.clone();
    let rub = move |at: (f64, f64)| {
        if let Some(id) = under(&rubbing, at) {
            onact.call(AnnotationAction::Erase { id });
        }
    };
    let (width, height) = size;
    let touch = if stylus() { "auto" } else { "pinch-zoom" };
    let strokes = marks.iter().filter(|mark| mark.words.is_none()).cloned().chain(now);
    rsx! {
        svg {
            "data-overlay": "ink",
            "data-marks": "{marks.len()}",
            width: "{width}",
            height: "{height}",
            view_box: "0 0 {width} {height}",
            style: "position:absolute; left:0; top:0; pointer-events:none; overflow:visible;",
            for mark in strokes {
                path {
                    key: "{mark.id}",
                    "data-mark": "{mark.id}",
                    d: path(&mark.points),
                    fill: "none",
                    stroke: css(mark.colour),
                    stroke_width: "{line(&mark):.2}",
                    stroke_opacity: if mark.wide { "0.3" } else { "1" },
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                }
            }
        }
        for mark in marks.iter().filter(|mark| mark.words.is_some()) {
            div {
                key: "{mark.id}",
                "data-mark": "{mark.id}",
                style: "position:absolute; left:{mark.points[0].0}px; top:{mark.points[0].1 - letters(mark.staff) * 0.8}px; color:{css(mark.colour)}; \
                        font:600 {letters(mark.staff)}px/1.2 system-ui, sans-serif; white-space:pre; pointer-events:none;",
                "{mark.words.as_deref().unwrap_or_default()}"
            }
        }
        if let Some(pen) = pen {
            div {
                "data-ink-press": "",
                // Two fingers still scroll and zoom; one draws, until a pen has.
                style: "position:absolute; left:0; top:0; width:100%; height:100%; cursor:crosshair; touch-action:{touch};",
                onpointerdown: {
                    let rub = rub.clone();
                    move |event: PointerEvent| {
                        event.stop_propagation();
                        if event.pointer_type() == "pen" && !stylus() {
                            stylus.set(true);
                        }
                        if !event.is_primary() || (stylus() && event.pointer_type() == "touch") {
                            return;
                        }
                        let at = (event.element_coordinates().x, event.element_coordinates().y);
                        match pen.nib {
                            Nib::Words => {
                                // Words under way elsewhere are put down first.
                                let mut put = put;
                                put();
                                typing.set(Some(at));
                            }
                            Nib::Eraser => {
                                held.set(true);
                                rub(at);
                            }
                            Nib::Pen | Nib::Highlighter => {
                                held.set(true);
                                drawn.set(vec![at]);
                            }
                        }
                    }
                },
                onpointermove: {
                    let rub = rub.clone();
                    move |event: PointerEvent| {
                        if !held() || !event.is_primary() {
                            return;
                        }
                        // Let go of outside the page, where nothing told us.
                        if event.held_buttons().is_empty() {
                            let mut let_go = let_go;
                            let_go();
                            return;
                        }
                        let at = (event.element_coordinates().x, event.element_coordinates().y);
                        if pen.nib == Nib::Eraser { rub(at); } else { drawn.write().push(at); }
                    }
                },
                onpointerup: move |_| {
                    let mut let_go = let_go;
                    let_go();
                },
                // Taken by the browser (two fingers scrolling): no line.
                onpointercancel: move |_| {
                    held.set(false);
                    drawn.write().clear();
                },
                onmousedown: move |event: MouseEvent| event.stop_propagation(),
                onclick: move |event: MouseEvent| event.stop_propagation(),
            }
        }
        if let Some(at) = typing().filter(|_| pen.is_some_and(|pen| pen.nib == Nib::Words)) {
            input {
                "data-ink-words": "",
                r#type: "text",
                maxlength: "{MOST_LETTERS}",
                // 16 px at least: smaller, a phone's browser zooms in on it.
                style: "position:absolute; left:{at.0 - 4.0}px; top:{at.1 - 18.0}px; width:200px; height:30px; box-sizing:border-box; padding:2px 6px; border:1px solid {css(pen.unwrap_or_default().colour)}; border-radius:6px; \
                        background:#fff; color:{css(pen.unwrap_or_default().colour)}; font:600 16px system-ui, sans-serif; outline:none;",
                onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                onmousedown: move |event: MouseEvent| event.stop_propagation(),
                onkeydown: move |event: KeyboardEvent| {
                    event.stop_propagation();
                    let mut put = put;
                    match event.key().to_string().as_str() {
                        "Escape" => {
                            words.set(String::new());
                            typing.set(None);
                            onleft.call(());
                        }
                        "Enter" => {
                            put();
                            onleft.call(());
                        }
                        _ => {}
                    }
                },
                oninput: move |event: FormEvent| words.set(event.value()),
                onblur: move |_| {
                    let mut put = put;
                    put();
                },
            }
        }
    }
}
