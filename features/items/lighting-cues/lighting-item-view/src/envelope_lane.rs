//! A clip's envelope, drawn and drawn on: a button for each parameter and
//! the picked one's curve over the clip. Dragging draws; a point under the
//! pointer is dragged with those picked with it; shift-drag picks a band of
//! points; alt-click takes a point away; a double-click takes the curve off.

use dioxus::prelude::*;
use lighting_item::ClipParam;

use crate::EditorLook;
use crate::model::{Change, ClipRow, Editor, envelopes};

const WIDE: f64 = 320.0;
const TALL: f64 = 64.0;

/// What a drag in the lane does.
#[derive(Debug, Clone, PartialEq)]
enum Drag {
    Draw(Vec<(f64, f64)>),
    Points { from: (f64, f64), to: (f64, f64) },
    Band { from: (f64, f64), to: (f64, f64) },
}

#[component]
pub fn EnvelopeLane(editor: Editor, row: ClipRow, look: EditorLook, run: Callback<Change>) -> Element {
    let mut param = use_signal(|| ClipParam::Level);
    let mut picked = use_signal(Vec::<usize>::new);
    let mut drag = use_signal(|| None::<Drag>);
    // Another clip's points, or another parameter's, aren't these.
    let mut shown = use_signal(|| (row.id, param()));
    if *shown.peek() != (row.id, param()) {
        shown.set((row.id, param()));
        picked.set(Vec::new());
        drag.set(None);
    }
    let params: Vec<ClipParam> = envelopes::params(&row).collect();
    let on = if params.contains(&param()) { param() } else { ClipParam::Level };
    let length = row.length.max(f64::EPSILON);
    // Where the pointer is, in beats of the clip and up the lane.
    let place = move |event: &PointerEvent| {
        let at = event.element_coordinates();
        ((at.x / WIDE).clamp(0.0, 1.0) * length, (1.0 - at.y / TALL).clamp(0.0, 1.0))
    };
    let xy = move |(beat, height): (f64, f64)| (beat / length * WIDE, (1.0 - height) * TALL);
    let path = |at: &mut dyn Iterator<Item = (f64, f64)>| at.map(xy).map(|(x, y)| format!("{x:.1},{y:.1}")).collect::<Vec<_>>().join(" ");
    let curve = path(&mut (0..=80).map(|n| {
        let beat = length * f64::from(n) / 80.0;
        (beat, envelopes::height_at(&row, on, beat))
    }));
    let drawn = match &*drag.read() {
        Some(Drag::Draw(points)) => path(&mut points.iter().copied()),
        _ => String::new(),
    };
    let band = match &*drag.read() {
        Some(Drag::Band { from, to }) => {
            let ((x0, y0), (x1, y1)) = (xy(*from), xy(*to));
            Some((x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()))
        }
        _ => None,
    };
    let moving = match &*drag.read() {
        Some(Drag::Points { from, to }) => (to.0 - from.0, to.1 - from.1),
        _ => (0.0, 0.0),
    };
    let dots = envelopes::dots(&row, on).into_iter().map(|(n, beat, height)| {
        let chosen = picked.read().contains(&n);
        let (beats, heights) = if chosen { moving } else { (0.0, 0.0) };
        let (x, y) = xy((beat + beats, (height + heights).clamp(0.0, 1.0)));
        let fill = if chosen { look.accent.clone() } else { look.ink.clone() };
        rsx! { circle { key: "{n}", cx: "{x:.1}", cy: "{y:.1}", r: "3.5", fill: "{fill}" } }
    });
    let edge = |one: ClipParam| if one == on { look.accent.clone() } else { look.rule.clone() };
    let (pressed, let_go, doubled) = (
        (editor.clone(), row.clone()),
        (editor.clone(), row.clone()),
        (editor.clone(), row.clone()),
    );
    rsx! {
        div { style: "margin-top:4px;",
            for one in params {
                div {
                    key: "{envelopes::label(one)}",
                    "data-envelope-param": "{envelopes::label(one)}",
                    "data-on": "{one == on}",
                    style: "display:inline-block; padding:1px 6px; margin:0 3px 3px 0; border:1px solid {edge(one)}; border-radius:3px; cursor:pointer; font-size:11px;",
                    onclick: move |_| param.set(one),
                    "{envelopes::label(one)}"
                }
            }
            div {
                "data-envelope-lane": "{envelopes::label(on)}",
                style: "position:relative; width:{WIDE}px; height:{TALL}px; border:1px solid {look.rule}; border-radius:3px; touch-action:none; cursor:crosshair;",
                onpointerdown: move |event| {
                    let at = place(&event);
                    let (editor, row) = &pressed;
                    let held = event.modifiers();
                    let under = envelopes::point_at(row, on, at, (WIDE, TALL));
                    drag.set(match under {
                        Some(n) if held.alt() => {
                            picked.set(Vec::new());
                            if let Some(change) = envelopes::without(editor, row, on, n) {
                                run.call(change);
                            }
                            None
                        }
                        Some(n) => {
                            if !picked.peek().contains(&n) {
                                picked.set(vec![n]);
                            }
                            Some(Drag::Points { from: at, to: at })
                        }
                        None if held.shift() => Some(Drag::Band { from: at, to: at }),
                        None => Some(Drag::Draw(vec![at])),
                    });
                },
                onpointermove: move |event| {
                    let at = place(&event);
                    if let Some(drag) = drag.write().as_mut() {
                        match drag {
                            Drag::Draw(path) => path.push(at),
                            Drag::Points { to, .. } | Drag::Band { to, .. } => *to = at,
                        }
                    }
                },
                onpointerup: move |_| {
                    let (editor, row) = &let_go;
                    let change = match drag.take() {
                        // A press that went nowhere is a click, not a stroke.
                        Some(Drag::Draw(path)) if path.len() > 1 => {
                            picked.set(Vec::new());
                            envelopes::stroke(editor, row, on, &path)
                        }
                        Some(Drag::Points { from, to }) if from != to => {
                            envelopes::moved(editor, row, on, &picked.peek(), to.0 - from.0, to.1 - from.1)
                        }
                        Some(Drag::Band { from, to }) => {
                            picked.set(envelopes::band(row, on, from, to));
                            None
                        }
                        _ => None,
                    };
                    if let Some(change) = change {
                        run.call(change);
                    }
                },
                ondoubleclick: move |_| {
                    let (editor, row) = &doubled;
                    picked.set(Vec::new());
                    if let Some(change) = envelopes::reset(editor, row, on) {
                        run.call(change);
                    }
                },
                svg {
                    width: "{WIDE}",
                    height: "{TALL}",
                    view_box: "0 0 {WIDE} {TALL}",
                    style: "pointer-events:none;",
                    polyline { points: "{curve}", fill: "none", stroke: "{look.accent}", stroke_width: "1.5" }
                    if !drawn.is_empty() {
                        polyline { points: "{drawn}", fill: "none", stroke: "{look.ink}", stroke_width: "1.5" }
                    }
                    if let Some((x, y, w, h)) = band {
                        rect { x: "{x:.1}", y: "{y:.1}", width: "{w:.1}", height: "{h:.1}", fill: "none", stroke: "{look.faint}" }
                    }
                    {dots}
                }
            }
        }
    }
}
