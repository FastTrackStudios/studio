//! A person's own marks over the chart shown: the pen, the highlighter,
//! words and the eraser, their colours, and undo of its own while they're
//! out. The marks are kept beside the song under the person's name
//! ([`MarksKept`](crate::supply::MarksKept)), never in the chart, and
//! nobody else on the chart sees them.

use annotations::{AnnotationAction, Annotations, Colour};
use app_frame::look::{INK, PILL, RIM};
use dioxus::prelude::*;
use notation_view::ink::{Nib, Pen, css};

use crate::actions::Action;
use crate::parts::ACCENT;
use crate::state::Keyflow;

/// One chart's marks as they're shown, and the steps back and forward.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Marking {
    /// The chart they're on, by where it came from.
    pub of: String,
    pub marks: Annotations,
    undo: Vec<Vec<AnnotationAction>>,
    redo: Vec<Vec<AnnotationAction>>,
}

impl Marking {
    /// `actions` done, all of them or none; what takes them back.
    fn done(&mut self, actions: &[AnnotationAction]) -> Option<Vec<AnnotationAction>> {
        let mut marks = self.marks.clone();
        let mut back = Vec::new();
        for action in actions {
            let applied = marks.apply(action).ok()?;
            // A mark comes back under another id: the steps that rub it out follow it there.
            let gone: Vec<u64> = match action {
                AnnotationAction::Erase { id } => vec![*id],
                AnnotationAction::Clear => marks.marks().iter().map(|mark| mark.id).collect(),
                AnnotationAction::Draw { .. } => Vec::new(),
            };
            let steps = self.undo.iter_mut().chain(&mut self.redo).flatten().chain(&mut back);
            for step in steps {
                if let AnnotationAction::Erase { id } = step
                    && let Some(at) = gone.iter().position(|was| was == id)
                    && let Some(AnnotationAction::Draw { mark }) = applied.undo.get(at)
                {
                    *id = mark.id;
                }
            }
            marks = applied.annotations;
            back.splice(0..0, applied.undo);
        }
        self.marks = marks;
        Some(back)
    }

    /// The person's own step. False: refused, nothing changed.
    pub fn act(&mut self, action: AnnotationAction) -> bool {
        let Some(back) = self.done(&[action]) else { return false };
        self.undo.push(back);
        self.redo.clear();
        true
    }

    /// The last step taken back (`true`), or done again.
    pub fn step(&mut self, back: bool) -> bool {
        let Some(actions) = (if back { &mut self.undo } else { &mut self.redo }).pop() else {
            return false;
        };
        let Some(again) = self.done(&actions) else { return false };
        if back {
            self.redo.push(again)
        } else {
            self.undo.push(again)
        }
        true
    }
}

impl Keyflow {
    /// The pen, while marks are being made.
    #[must_use]
    pub fn annotating(self) -> Option<Pen> {
        *self.pen.read()
    }

    /// The pen out, or put away.
    pub(crate) fn toggle_pen(self) {
        let (mut pen, mut last) = (self.pen, self.last_pen);
        let now = *pen.peek();
        match now {
            Some(now) => {
                last.set(now);
                pen.set(None);
            }
            None => {
                let was = *last.peek();
                pen.set(Some(was));
            }
        }
    }

    /// A mark made or rubbed out, and kept.
    pub fn annotate(self, action: AnnotationAction) {
        let mut marking = self.marking;
        if marking.write().act(action) {
            self.keep_marks();
        }
    }

    /// The last mark made taken back (`true`), or made again.
    pub(crate) fn step_marks(self, back: bool) {
        let mut marking = self.marking;
        if marking.write().step(back) {
            self.keep_marks();
        }
    }

    /// The marks of the chart at `from`, as it's shown: nothing until
    /// they're read, then with any made meanwhile.
    pub(crate) fn show_marks(self, from: &str) {
        let mut marking = self.marking;
        if marking.peek().of == from {
            return;
        }
        marking.set(Marking {
            of: from.to_owned(),
            ..Marking::default()
        });
        self.keep_marks();
    }

    /// The marks shown brought together with those kept, and both kept.
    fn keep_marks(self) {
        let keeper = self.supply.peek().as_ref().and_then(|supply| supply.marks.clone());
        let (of, marks) = {
            let now = self.marking.peek();
            (now.of.clone(), now.marks.clone())
        };
        let Some(keeper) = keeper.filter(|_| !of.is_empty()) else { return };
        let keeping = (keeper.0)(&of, marks);
        dioxus::core::spawn_forever(async move {
            let kept = keeping.await;
            let mut marking = self.marking;
            // Another chart is shown by now: these are kept, and read when it's back.
            if marking.peek().of != of {
                return;
            }
            match kept {
                Ok(kept) => {
                    let merged = marking.peek().marks.merge(&kept);
                    if merged != marking.peek().marks {
                        marking.write().marks = merged;
                    }
                }
                Err(why) => {
                    tracing::warn!(keyflow.path = %of, %why, "keyflow: marks not kept");
                    let mut said = self.said;
                    said.set(Some(format!("Your marks aren't saved: {why}")));
                }
            }
        });
    }
}

/// The tools while marks are made: what they're made with, the colours,
/// undo, clear and done, a thumb's size. Over the foot of the chart, or
/// `stacked` with what else is there.
#[component]
pub fn PenTools(#[props(default)] stacked: bool) -> Element {
    let place = if stacked {
        ""
    } else {
        "position:absolute; left:0; right:0; bottom:12px; z-index:4;"
    };
    let keyflow: Keyflow = use_context();
    let Some(pen) = keyflow.annotating() else { return rsx! {} };
    // Every mark gone is a press twice.
    let mut sure = use_signal(|| false);
    let mut set = keyflow.pen;
    const SIDE: u32 = 40;
    let button = |mark: &'static str, label: &'static str, on: bool, glyph: &'static str, press: EventHandler<()>| {
        let (ink, ground) = if on { ("#ffffff", ACCENT) } else { (INK, "transparent") };
        rsx! {
            div {
                "data-pen": "{mark}",
                "data-on": "{on}",
                role: "button",
                title: "{label}",
                "aria-label": "{label}",
                style: "flex:none; width:{SIDE}px; height:{SIDE}px; border-radius:{SIDE / 2}px; display:flex; align-items:center; justify-content:center; background:{ground}; cursor:pointer; touch-action:manipulation;",
                onclick: move |_| press.call(()),
                svg { width: "18", height: "18", view_box: "0 0 18 18", fill: "none", stroke: ink, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round", path { d: glyph } }
            }
        }
    };
    let nib = |to: Nib| {
        EventHandler::new(move |()| {
            sure.set(false);
            set.set(Some(Pen { nib: to, ..pen }))
        })
    };
    let line = rsx! { div { style: "flex:none; width:1px; height:20px; margin:0 4px; background:{RIM};" } };
    rsx! {
        div {
            "data-pen-tools": "",
            style: "{place} display:flex; justify-content:center; padding:0 6px; pointer-events:none;",
            div { style: "pointer-events:auto; display:flex; flex-wrap:wrap; justify-content:center; align-items:center; gap:2px; padding:4px; border:1px solid {RIM}; border-radius:25px; background:{PILL}; box-shadow:0 6px 24px rgba(0,0,0,0.45);",
                {button("pen", "Pen", pen.nib == Nib::Pen, "M3 15l1-4L12.5 2.5l3 3L7 14z", nib(Nib::Pen))}
                {button("highlighter", "Highlighter", pen.nib == Nib::Highlighter, "M6 9l6-6 3 3-6 6zM6 9l-1.5 4L9 12M3 16h12", nib(Nib::Highlighter))}
                {button("words", "Words", pen.nib == Nib::Words, "M4 5V3.5h10V5M9 3.5v11M7 14.5h4", nib(Nib::Words))}
                {button("eraser", "Eraser", pen.nib == Nib::Eraser, "M7 14.5L3 10.5 10.5 3l4.5 4.5-7 7zM6.5 7l4.5 4.5M7 14.5h8", nib(Nib::Eraser))}
                {line.clone()}
                for colour in Colour::ALL {
                    div {
                        key: "{colour:?}",
                        "data-colour": "{colour:?}",
                        "data-on": "{colour == pen.colour}",
                        role: "button",
                        "aria-label": "{colour:?}",
                        style: "flex:none; width:32px; height:{SIDE}px; display:flex; align-items:center; justify-content:center; cursor:pointer; touch-action:manipulation;",
                        // An eraser has no colour: choosing one is wanting to draw.
                        onclick: move |_| set.set(Some(Pen { colour, nib: if pen.nib == Nib::Eraser { Nib::Pen } else { pen.nib } })),
                        div { style: "width:18px; height:18px; border-radius:50%; background:{css(colour)}; box-shadow:0 0 0 {gap(colour == pen.colour)}px {PILL}, 0 0 0 {gap(colour == pen.colour) + 2 - u32::from(colour != pen.colour)}px {ring(colour == pen.colour)};" }
                    }
                }
                // Narrower than all of them in a row, the rest are a row of their own.
                if keyflow.viewport.read().is_none_or(|(width, _)| width >= 520.0) {
                    {line}
                }
                {button("undo", "Undo", false, "M6 3L3 6l3 3M3 6h7a4 4 0 0 1 0 8H7", EventHandler::new(move |()| keyflow.step_marks(true)))}
                if sure() {
                    div {
                        "data-pen": "clear-sure",
                        role: "button",
                        style: "flex:none; height:{SIDE}px; padding:0 12px; border-radius:{SIDE / 2}px; display:flex; align-items:center; background:#DC2626; color:#fff; font-size:13px; font-weight:700; cursor:pointer; touch-action:manipulation;",
                        onclick: move |_| { sure.set(false); keyflow.annotate(AnnotationAction::Clear); },
                        "Clear all"
                    }
                } else {
                    {button("clear", "Clear every mark", false, "M3 5h12M7 5V3h4v2M5 5l.8 10h6.4L13 5", EventHandler::new(move |()| sure.set(!keyflow.marking.peek().marks.marks().is_empty())))}
                }
                {button("done", "Done", false, "M3.5 9.5l3.5 3.5 7.5-8", EventHandler::new(move |()| keyflow.run(Action::Annotate)))}
            }
        }
    }
}

/// The rim round a colour: lit when it's the pen's, and always there faintly, for black on a dark bar.
fn ring(on: bool) -> &'static str {
    if on { "#ffffff" } else { "rgba(255,255,255,0.22)" }
}

/// Between a colour and its rim, px.
fn gap(on: bool) -> u32 {
    if on { 2 } else { 0 }
}

#[cfg(test)]
mod tests {
    use annotations::{Anchor, Kind, Mark, Point};

    use super::*;

    fn draw(id: u64) -> AnnotationAction {
        let points = vec![Point { across: 0.0, down: 0.0 }];
        AnnotationAction::Draw {
            mark: Mark {
                id,
                on: Anchor {
                    section: "Verse".into(),
                    bar: 1,
                },
                colour: Colour::Red,
                kind: Kind::Ink { points },
            },
        }
    }

    #[test]
    fn every_step_goes_back_and_comes_again() {
        let mut marking = Marking::default();
        assert!(marking.act(draw(1)) && marking.act(draw(2)));
        assert!(!marking.act(draw(2)), "the same mark twice is refused");
        assert!(marking.act(AnnotationAction::Clear));
        assert!(marking.marks.marks().is_empty());
        assert!(marking.step(true));
        assert_eq!(marking.marks.marks().len(), 2, "both back");
        assert!(marking.step(false) && marking.marks.marks().is_empty());
        assert!(marking.step(true) && marking.step(true));
        assert_eq!(
            marking.marks.marks().len(),
            1,
            "the second's own step, though it came back as another"
        );
        assert!(marking.step(true) && marking.marks.marks().is_empty() && !marking.step(true));
        for left in [1, 2, 0] {
            assert!(marking.step(false));
            assert_eq!(marking.marks.marks().len(), left, "each again, in turn");
        }
        assert!(marking.step(true) && marking.step(true));
        assert!(marking.act(draw(9)) && !marking.step(false), "a new step: nothing to do again");
    }
}
