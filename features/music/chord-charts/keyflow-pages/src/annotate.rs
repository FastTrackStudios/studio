//! A person's own marks over the chart shown: the pen, the highlighter,
//! words and the eraser, their colours, and undo of its own while they're
//! out. The marks are kept beside the song under the person's name
//! ([`MarksKept`](crate::supply::MarksKept)), never in the chart, and
//! nobody else on the chart sees them.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash as _, Hasher as _};

use annotations::{Anchor, AnnotationAction, Annotations, Colour, Mark};
use app_frame::look::{INK, PILL, RIM};
use chart::{ChartPage, PageBar, PageSection};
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

    /// Every mark, and every step's, held to where `to` says its bar went:
    /// not a step of the person's own. True when any of them moved.
    fn rehold(&mut self, to: impl Fn(&Anchor) -> Option<Anchor>) -> bool {
        let mut marks = self.marks.clone();
        let mut ids = BTreeMap::new();
        for mark in self.marks.marks() {
            let Some(on) = to(&mark.on) else { continue };
            // The same on this person's other devices, which move it too.
            let mut id = std::hash::DefaultHasher::new();
            (mark.id, &on.section, on.bar).hash(&mut id);
            let moved = Mark {
                id: id.finish(),
                on,
                ..mark.clone()
            };
            ids.insert(mark.id, moved.id);
            for action in [AnnotationAction::Erase { id: mark.id }, AnnotationAction::Draw { mark: moved }] {
                let Ok(applied) = marks.apply(&action) else { return false };
                marks = applied.annotations;
            }
        }
        for step in self.undo.iter_mut().chain(&mut self.redo).flatten() {
            match step {
                AnnotationAction::Erase { id } => *id = ids.get(id).copied().unwrap_or(*id),
                AnnotationAction::Draw { mark } => mark.on = to(&mark.on).unwrap_or_else(|| mark.on.clone()),
                AnnotationAction::Clear => {}
            }
        }
        self.marks = marks;
        !ids.is_empty()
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

/// The section name of a mark whose bar isn't in the chart now, after its
/// own: it waits there in case the bar comes back (an undo).
const GONE: &str = " (gone)";

/// Where a chart's bars went in one change of it.
struct Went {
    /// Each bar that isn't where it was; `GONE` when it was taken out.
    moved: BTreeMap<Anchor, Anchor>,
    /// The bars that weren't there before.
    new: BTreeSet<Anchor>,
}

/// `bar` as it's written, wherever it is and whenever it plays.
fn written(bar: &PageBar) -> PageBar {
    PageBar {
        number: 0,
        plays: Vec::new(),
        ..bar.clone()
    }
}

impl Went {
    fn between(was: &ChartPage, now: &ChartPage) -> Went {
        let same = |a: &PageSection, b: &PageSection| {
            a.bars.len() == b.bars.len() && a.bars.iter().zip(&b.bars).all(|(a, b)| written(a) == written(b))
        };
        // Which section each became: the one with its name and its bars,
        // else with its bars, else with its name, else the next one left when
        // as many are left on both sides.
        let mut became: Vec<Option<usize>> = vec![None; was.sections.len()];
        let mut left: BTreeSet<usize> = (0..now.sections.len()).collect();
        let rules: [&dyn Fn(&PageSection, &PageSection) -> bool; 3] =
            [&|a, b| a.name == b.name && same(a, b), &|a, b| same(a, b), &|a, b| a.name == b.name];
        for rule in rules {
            for (section, to) in was.sections.iter().zip(&mut became).filter(|(_, to)| to.is_none()) {
                *to = left.iter().copied().find(|at| rule(section, &now.sections[*at]));
                if let Some(at) = to {
                    left.remove(at);
                }
            }
        }
        if became.iter().filter(|to| to.is_none()).count() == left.len() {
            for (to, at) in became.iter_mut().filter(|to| to.is_none()).zip(std::mem::take(&mut left)) {
                *to = Some(at);
            }
        }
        let anchor = |section: &PageSection, at: usize| Anchor {
            section: section.name.clone(),
            bar: at as u32 + 1,
        };
        let mut moved = BTreeMap::new();
        let mut new: BTreeSet<Anchor> = now
            .sections
            .iter()
            .flat_map(|section| (0..section.bars.len()).map(|at| anchor(section, at)))
            .collect();
        for (section, to) in was.sections.iter().zip(&became) {
            let to = to.map(|at| &now.sections[at]);
            // Its bars alike from its start and from its end; between them
            // one for one, or taken out.
            let theirs = to.map_or(&[][..], |to| &to.bars);
            let alike = |(a, b): &(&PageBar, &PageBar)| written(a) == written(b);
            let most = section.bars.len().min(theirs.len());
            let first = section.bars.iter().zip(theirs).take_while(alike).count();
            let last = section
                .bars
                .iter()
                .rev()
                .zip(theirs.iter().rev())
                .take(most - first)
                .take_while(alike)
                .count();
            for at in 0..section.bars.len() {
                let there = if section.bars.len() == theirs.len() || at < first {
                    Some(at)
                } else if at >= section.bars.len() - last {
                    Some(at + theirs.len() - section.bars.len())
                } else {
                    // One of those changed: one for one while both have them.
                    Some(at).filter(|at| *at < theirs.len() - last)
                };
                let from = anchor(section, at);
                let on = match to.zip(there) {
                    Some((to, there)) => anchor(to, there),
                    None => Anchor {
                        section: format!("{}{GONE}", section.name),
                        bar: from.bar,
                    },
                };
                new.remove(&on);
                if on != from {
                    moved.insert(from, on);
                }
            }
        }
        Went { moved, new }
    }

    fn anywhere(&self) -> bool {
        !self.moved.is_empty() || !self.new.is_empty()
    }

    /// Where the bar `on` is now. None: where it was.
    fn to(&self, on: &Anchor) -> Option<Anchor> {
        let back = || {
            let was = Anchor {
                section: on.section.strip_suffix(GONE)?.to_owned(),
                bar: on.bar,
            };
            self.new.contains(&was).then_some(was)
        };
        self.moved.get(on).cloned().or_else(back)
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
            self.keep_if_new();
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

    /// The chart shown went from `was` to `now`: its marks stay on their
    /// bars, whatever its sections are called and wherever they are now.
    pub(crate) fn marks_follow(self, was: &ChartPage, now: &ChartPage) {
        let mut marking = self.marking;
        let nothing = {
            let marking = marking.peek();
            marking.of != self.chart.peek().from || (marking.marks.marks().is_empty() && marking.undo.is_empty() && marking.redo.is_empty())
        };
        if nothing {
            return;
        }
        let went = Went::between(was, now);
        if went.anywhere() && marking.write().rehold(|on| went.to(on)) {
            self.keep_marks();
        }
    }

    /// The marks of the chart kept at `from` are kept at `to` too: it's
    /// kept there from now on.
    pub(crate) fn carry_marks(self, from: &str, to: &str) {
        let mut marking = self.marking;
        if marking.peek().of == from {
            to.clone_into(&mut marking.write().of);
            self.keep_marks();
        }
        // What was kept and isn't shown yet, or is on a chart that isn't.
        let Some(keeper) = self.supply.peek().as_ref().and_then(|supply| supply.marks.clone()) else {
            return;
        };
        let to = to.to_owned();
        let had = (keeper.0)(from, Annotations::default());
        dioxus::core::spawn_forever(async move {
            let Ok(had) = had.await else { return };
            if had == Annotations::default() {
                return;
            }
            if let Err(why) = (keeper.0)(&to, had).await {
                tracing::warn!(%why, "keyflow: the marks can't be kept with the chart's copy");
                return;
            }
            // Shown there already: read again with what was brought.
            if marking.peek().of == to {
                self.keep_marks();
            }
        });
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
    const SIDE: u32 = 44;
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
                if keyflow.viewport.read().is_none_or(|(width, _)| width >= 540.0) {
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
        // Which it is, whatever its id becomes.
        let across = id as f32 / 10.0;
        let points = vec![Point { across, down: 0.0 }];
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

    fn page(sections: &[(&str, &[&str])]) -> ChartPage {
        let mut text = "Steady - Keyflow\n#G 92bpm 4/4\n".to_owned();
        for (name, bars) in sections {
            text.push_str(&format!("\n{name} {}\n{}\n", bars.len(), bars.join("\n")));
        }
        chart_editing::page_of(&text, &tempo_map::TempoMap::default(), "Steady").expect("a page")
    }

    /// Marks on every bar of `page`, as `(section, bar)`, then what `went` makes of them.
    fn after(marking: &mut Marking, was: &ChartPage, now: &ChartPage) -> Vec<(String, u32)> {
        let went = Went::between(was, now);
        marking.rehold(|on| went.to(on));
        let mut marks: Vec<&Mark> = marking.marks.marks().iter().collect();
        marks.sort_by(|a, b| a.kind.points()[0].across.total_cmp(&b.kind.points()[0].across));
        marks.iter().map(|mark| (mark.on.section.clone(), mark.on.bar)).collect()
    }

    #[test]
    fn a_mark_stays_on_its_bar_when_sections_are_numbered_again_moved_and_grown() {
        let one = page(&[("VS", &["G", "C"]), ("CH", &["D", "Em"])]);
        // On the C, and on the D.
        let named = |page: &ChartPage, section: usize| page.sections[section].name.clone();
        let on = |section: String, bar: u32| Anchor { section, bar };
        let mut marking = Marking::default();
        for (id, on) in [(1, on(named(&one, 0), 2)), (2, on(named(&one, 1), 1))] {
            let AnnotationAction::Draw { mark } = draw(id) else {
                unreachable!()
            };
            assert!(marking.act(AnnotationAction::Draw { mark: Mark { on, ..mark } }));
        }
        // A verse before it: the first one is called something else now.
        let two = page(&[("VS", &["Am", "F"]), ("VS", &["G", "C"]), ("CH", &["D", "Em"])]);
        assert_ne!(named(&two, 1), named(&one, 0), "numbered again");
        assert_eq!(after(&mut marking, &one, &two), [(named(&two, 1), 2), (named(&two, 2), 1)]);
        // The chorus first, a bar more in front of its D.
        let moved = page(&[("CH", &["D", "Em"]), ("VS", &["Am", "F"]), ("VS", &["G", "C"])]);
        assert_eq!(after(&mut marking, &two, &moved), [(named(&moved, 2), 2), (named(&moved, 0), 1)]);
        let grown = page(&[("CH", &["Bm", "D", "Em"]), ("VS", &["Am", "F"]), ("VS", &["G", "C"])]);
        assert_eq!(after(&mut marking, &moved, &grown), [(named(&grown, 2), 2), (named(&grown, 0), 2)]);
        // Its section taken out, and back: on no other bar meanwhile.
        let without = page(&[("CH", &["Bm", "D", "Em"]), ("VS", &["Am", "F"])]);
        let gone = after(&mut marking, &grown, &without);
        assert!(!without.sections.iter().any(|section| section.name == gone[0].0), "{gone:?}");
        assert_eq!(after(&mut marking, &without, &grown)[0], (named(&grown, 2), 2));
        // The person's own steps still find them.
        assert!(marking.step(true) && marking.step(true));
        assert!(marking.marks.marks().is_empty());
    }
}
