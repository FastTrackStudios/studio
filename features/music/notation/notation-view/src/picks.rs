//! Selected notes on the page: which notehead or rest a press is on, what a
//! box holds, and what the keys do to them, as in MuseScore's normal mode.
//! What a change does to the music is keyflow-lang's
//! ([`keyflow_lang::edit::notes`]); this is how the page reaches it.
//!
//! The selection is the note input state's `picks` and `pivot` (what
//! Shift+click measures from), so it is one thing whichever mode the page is
//! in. [`Editing::selected`] follows it: the beat of its first note, or, for
//! a bar pressed, that bar, whose notes are then the picks.

use chart::{Articulation, ChartAction, ChartPage, ChartViewAction, NoteMark};
use keyflow_lang::edit::close_up::{close_up, whole_bars};
use keyflow_lang::edit::music::{Event, MARKS};
use keyflow_lang::edit::notes::{self, Change, Phrase, Pick};
use keyflow_lang::edit::{Duration, EventKind, Mode, Outcome, Pos, Score, Target, Value, slashes};
use tool::{Anchor, Geometry, Point, Rect};

use crate::gesture::{self, Editing, Selected};
use crate::modes::{self, Model};
use crate::tools::Context;

/// How far from a notehead a press still takes it, pixels.
const NEAR: f64 = 4.0;

/// What a drag is doing until its release.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Drag {
    /// The notes moved this many staff steps up, each `step` pixels.
    Notes { by: i32, step: f64 },
    /// The notes selected carried so that the one pressed, at `from`, is at
    /// `to`: copied there with Ctrl held. `line` is where that is drawn.
    Carry { from: Pos, to: Pos, copy: bool, line: Rect },
    /// A box drawn, and what's in it selected.
    Box(Rect),
}

/// The note, rest or melody's slash `anchor` is. A bar of chords' slash is
/// none of them: it is its beat, where a chord symbol goes.
fn pick_of(score: &Score, anchor: &Anchor) -> Option<Pick> {
    let nth = match anchor.kind.as_str() {
        "note" => Some(anchor.num("nth") as u8),
        "rest" => None,
        _ => return None,
    };
    let bar = anchor.num("bar") as u32;
    if bar == 0 {
        return None;
    }
    let at = modes::pos(score, bar, anchor.num("tick") as i32);
    let pick = notes::drawn(score, at, anchor.num("voice") as u8, nth)?;
    // Under a bar of chords with no line written is a bar's rest: what's
    // drawn there is the chords' slashes and rests, not it.
    let chords_own = match nth {
        Some(_) => notes::event_of(score, pick).is_none_or(|event| event.kind == EventKind::Rest),
        None => pick.tick != at.tick && score.voice_bars(pick.voice).get(pick.bar).is_some_and(|bar| !bar.written),
    };
    (!chords_own && is_note(score, pick)).then_some(pick)
}

/// Whether `pick` is a note or a rest, or a slash of a melody: not the
/// chords' slash.
fn is_note(score: &Score, pick: Pick) -> bool {
    notes::event_of(score, pick).is_some_and(|event| event.kind != EventKind::Slash || slashes::of_melody(score, pick))
}

/// Whether `pick` is a note, not a rest.
#[must_use]
pub fn is_pitched(score: &Score, pick: Pick) -> bool {
    notes::event_of(score, pick).is_some_and(|event| event.pitch().is_some())
}

/// What a press at `at` picks: the notehead or rest under it, else the
/// nearest one within a few pixels, when nothing else that's pressed for
/// itself (a chord symbol, words, a section's label) is there.
#[must_use]
pub fn at(geometry: &Geometry, score: &Score, at: Point) -> Option<(Pick, Rect)> {
    let under = geometry.at(at);
    if let Some(on) = under.iter().find_map(|anchor| Some((pick_of(score, anchor)?, anchor.rect))) {
        return Some(on);
    }
    if under.iter().any(|anchor| {
        !matches!(anchor.kind.as_str(), "bar" | "beat" | "note" | "rest") && crate::tools::PRESSABLE.contains(&anchor.kind.as_str())
    }) {
        return None;
    }
    let away = |rect: &Rect| {
        let x = (rect.x - at.x).max(at.x - rect.x - rect.w).max(0.0);
        let y = (rect.y - at.y).max(at.y - rect.y - rect.h).max(0.0);
        x.hypot(y)
    };
    geometry
        .of_kind("note")
        .chain(geometry.of_kind("rest"))
        .map(|anchor| (away(&anchor.rect), anchor))
        .filter(|(far, _)| *far <= NEAR)
        .min_by(|(a, _), (b, _)| a.total_cmp(b))
        .and_then(|(_, anchor)| Some((pick_of(score, anchor)?, anchor.rect)))
}

/// The noteheads and rests in the box `rect`: those whose middle is in it.
#[must_use]
pub fn boxed(geometry: &Geometry, score: &Score, rect: Rect) -> Vec<Pick> {
    let inside = |anchor: &&Anchor| {
        rect.contains(Point {
            x: anchor.rect.x + anchor.rect.w / 2.0,
            y: anchor.rect.y + anchor.rect.h / 2.0,
        })
    };
    let mut picks: Vec<Pick> = geometry
        .of_kind("note")
        .chain(geometry.of_kind("rest"))
        .filter(inside)
        .filter_map(|anchor| pick_of(score, anchor))
        .collect();
    notes::settle(score, &mut picks);
    picks
}

/// The anchors of `picks`: what's drawn selected.
#[must_use]
pub fn drawn<'a>(geometry: &'a Geometry, score: &Score, picks: &[Pick]) -> Vec<&'a Anchor> {
    if picks.is_empty() {
        return Vec::new();
    }
    let bars: std::collections::BTreeSet<usize> = picks.iter().map(|pick| pick.bar + 1).collect();
    geometry
        .of_kind("note")
        .chain(geometry.of_kind("rest"))
        .filter(|anchor| bars.contains(&(anchor.num("bar") as usize)))
        .filter(|anchor| pick_of(score, anchor).is_some_and(|drawn| picks.iter().any(|pick| pick.covers(drawn))))
        .collect()
}

/// The beat `pick` is on, as Normal mode selects it.
fn beat_of(page: &ChartPage, pick: Pick) -> Selected {
    let bar = pick.bar as u32 + 1;
    let beat = page.bar(bar).map_or(chart::TICKS_PER_WHOLE / 4, chart::PageBar::beat_ticks).max(1);
    Selected::Beat {
        bar,
        beat: pick.tick / beat + 1,
    }
}

/// The notes and rests of `picks`, the chords' slashes among them left out.
fn only_notes(score: &Score, mut picks: Vec<Pick>) -> Vec<Pick> {
    picks.retain(|pick| is_note(score, *pick));
    picks
}

impl Context {
    /// Whether notes themselves are selected, not a bar with its notes.
    #[must_use]
    pub fn has_notes(&self) -> bool {
        !self.input.mode().is_input() && !self.input.state.picks.is_empty() && matches!(self.editing.selected, Selected::Beat { .. })
    }

    /// A step of the input's taken: what it is now, and what it says. In an
    /// input mode what was just entered is what a mark or a palette goes on,
    /// or the cursor's place with nothing entered. Returns the edit it makes.
    pub fn take(&mut self, step: modes::Step) -> Option<ChartAction> {
        self.input = step.input;
        self.said = step.said;
        if self.input.mode().is_input() {
            let state = &self.input.state;
            let Pos { bar, tick } = state.selected.unwrap_or(state.cursor);
            self.editing.selected = beat_of(
                &self.page,
                Pick {
                    bar,
                    tick,
                    voice: state.voice,
                    head: None,
                },
            );
        }
        step.action
    }

    /// `picks` selected, and nothing else.
    pub fn choose(&mut self, picks: Vec<Pick>) {
        let selected = picks.first().map_or(Selected::Nothing, |pick| beat_of(&self.page, *pick));
        self.editing = Editing { selected, typing: None };
        self.input.state.picks = picks;
    }

    /// The notes an edit has just written selected themselves, whatever was
    /// before, and measured from the first of them.
    fn choose_written(&mut self) {
        let picks = self.input.state.picks.clone();
        self.input.state.pivot = picks.first().copied();
        self.choose(picks);
    }

    /// What the notes selected have in common; none in note input, which
    /// shows the next note's.
    pub fn in_common(&self) -> Option<notes::Common> {
        let model = self.model.as_deref().filter(|_| !self.input.mode().is_input())?;
        notes::common(&model.score, &self.input.state.picks)
    }

    /// With a note selected and a bar Shift+clicked: the notes from the one
    /// pressed first to the end of that bar, or back to its start. None when
    /// no notes were selected: a bar's own are picked without a pivot.
    fn notes_to_bar(&self) -> Option<Vec<Pick>> {
        let Selected::Bars { from, to } = self.editing.selected else {
            return None;
        };
        let score = &self.model.as_ref()?.score;
        let pivot = self.input.state.pivot?;
        let had = u32::try_from(self.input.state.picks.first()?.bar).ok()? + 1;
        // The other of the two is the bar pressed.
        let pressed = match had {
            had if had == from => to,
            had if had == to => from,
            _ => return None,
        };
        let bar = usize::try_from(pressed).ok()?.checked_sub(1)?;
        let starts = score.voice_bars(pivot.voice).get(bar)?.starts();
        let tick = if bar < pivot.bar { 0 } else { *starts.last()? };
        let end = Pick {
            bar,
            tick,
            voice: pivot.voice,
            head: None,
        };
        Some(only_notes(score, notes::between(score, pivot, end)))
    }

    /// The notes of the bars selected, picked: what the note keys do then is
    /// done to all of them. Anything else selected has none.
    pub fn pick_bars(&mut self) {
        if let Some(picks) = self.notes_to_bar() {
            return self.choose(picks);
        }
        let bars = match self.editing.selected {
            Selected::Bar(bar) => Some((bar, bar)),
            Selected::Bars { from, to } => Some((from, to)),
            _ => None,
        };
        self.input.state.pivot = None;
        self.input.state.picks = match (bars, &self.model) {
            (Some((from, to)), Some(model)) if from > 0 => {
                only_notes(&model.score, notes::in_bars(&model.score, from as usize - 1, to as usize - 1))
            }
            _ => Vec::new(),
        };
    }

    /// `action` as a reach over the bars selected: one bar further, on to an
    /// end of the chart, or all of it. The end that moves is the one away
    /// from where the reach began, so going back past that goes on the other
    /// way. False when it isn't one, or no bar is selected.
    pub fn reach_bars(&mut self, action: ChartViewAction) -> bool {
        use ChartViewAction as A;
        let numbers = gesture::numbers(&self.page);
        let (Some(&first), Some(&last)) = (numbers.first(), numbers.last()) else {
            return false;
        };
        let (from, to) = match self.editing.selected {
            _ if action == A::SelectWholeChart => (first, first),
            Selected::Bar(bar) | Selected::Beat { bar, .. } => (bar, bar),
            Selected::Bars { from, to } => (from, to),
            _ => return false,
        };
        let pivot = self.bar_pivot.filter(|bar| [from, to].contains(bar)).unwrap_or(from);
        let moving = if pivot == from { to } else { from };
        let reached = match action {
            A::ExtendChartSelection { by } | A::ExtendChartSelectionBar { by } => gesture::bar_from(&self.page, moving, by.signum()),
            A::ExtendChartToFirst => first,
            A::ExtendChartToLast | A::SelectWholeChart => last,
            _ => return false,
        };
        self.input.state.mode = Mode::Normal;
        self.editing = Editing {
            selected: Selected::Bars {
                from: pivot.min(reached),
                to: pivot.max(reached),
            },
            typing: None,
        };
        self.bar_pivot = Some(pivot);
        self.input.state.pivot = None;
        self.pick_bars();
        self.said = None;
        true
    }

    /// `pick` pressed: selected alone; with Shift, everything from the last
    /// one pressed to it; with Ctrl, added or taken out.
    pub fn press_note(&mut self, model: &Model, pick: Pick, held: crate::keys::Held) {
        let score = &model.score;
        let state = &mut self.input.state;
        let mut picks = std::mem::take(&mut state.picks);
        if held.ctrl {
            // A bar's notes were the bar's: a note added starts afresh.
            if !matches!(self.editing.selected, Selected::Beat { .. }) {
                picks.clear();
            }
            notes::toggle(score, &mut picks, pick);
            state.pivot = Some(pick);
        } else if let Some(pivot) = state.pivot.filter(|_| held.shift && !picks.is_empty()) {
            picks = only_notes(score, notes::between(score, pivot, pick));
        } else {
            picks = vec![pick];
            state.pivot = Some(pick);
        }
        self.choose(picks);
    }

    /// Out of note input: the note entered last is selected, so it can be
    /// changed at once.
    pub fn leave_input(&mut self) {
        self.pick_bars();
        let (Some(model), Some(at)) = (
            self.model.clone(),
            self.input.state.selected.filter(|_| self.input.state.target == Target::Notes),
        ) else {
            return;
        };
        let Some(pick) = notes::drawn(&model.score, at, self.input.state.voice, None).filter(|pick| is_note(&model.score, *pick)) else {
            return;
        };
        self.input.state.pivot = Some(pick);
        self.choose(vec![pick]);
    }

    /// The status line for the notes selected.
    #[must_use]
    pub fn described(&self) -> Option<String> {
        let model = self.model.as_ref().filter(|_| self.has_notes())?;
        notes::describe(&model.score, &self.input.state.picks)
    }

    /// The notes selected with `by` staff steps added, as a drag has them
    /// now: what they'd be, or why they can't.
    #[must_use]
    pub fn dragged(&self, by: i32) -> Option<String> {
        let mut score = self.model.as_ref()?.score.clone();
        let mut picks = self.input.state.picks.clone();
        let out = notes::change(&mut score, &mut picks, Change::Steps(by));
        out.refused.or_else(|| notes::describe(&score, &picks))
    }

    /// The notes selected carried to another place, or copied there, as one
    /// edit ([`Drag::Carry`]).
    pub fn carry(&mut self, from: Pos, to: Pos, copy: bool) -> Option<ChartAction> {
        let out = self.edit(|picks, score| notes::carry(score, picks, from, to, copy));
        if out.is_some() {
            let picks = self.input.state.picks.clone();
            self.choose(picks);
        }
        out
    }

    /// Where the pointer at `at` would put the note pressed, by the grid of
    /// its own length, and a line over the staff there: note input's shadow,
    /// asked in Normal mode, and at any height.
    pub fn place_under(&self, geometry: &Geometry, note: Pick, at: Point) -> Option<(Pos, Rect)> {
        let model = self.model.as_deref()?;
        let (to, x, staff) = crate::shadow::place(geometry, model, &entering(&self.input, Some(model), note), at)?;
        Some((
            to,
            Rect {
                x: x - 1.0,
                y: staff.y - staff.h / 2.0,
                w: 2.0,
                h: 2.0 * staff.h,
            },
        ))
    }

    /// `change` done to the notes selected, as one edit.
    pub fn change(&mut self, change: Change) -> Option<ChartAction> {
        self.edit(|picks, score| notes::change(score, picks, change))
    }

    /// The notes selected and the chart changed by `how`, as one edit.
    fn edit(&mut self, how: impl Fn(&mut Vec<Pick>, &mut Score) -> Outcome) -> Option<ChartAction> {
        let model = self.model.clone()?;
        let step = modes::edit(&model, &self.input, |state, score| how(&mut state.picks, score));
        self.input = step.input;
        self.said = step.said;
        // A bar's notes stay the bar's: there is no note to measure from.
        if !matches!(self.editing.selected, Selected::Beat { .. }) {
            self.input.state.pivot = None;
            return step.action;
        }
        let picks = self.input.state.picks.clone();
        // Shift+click still measures from what was pressed, if it's there.
        let pivot = self
            .input
            .state
            .pivot
            .and_then(|pivot| picks.iter().find(|pick| pick.pos() == pivot.pos() && pick.voice == pivot.voice));
        self.input.state.pivot = pivot.or(picks.first()).copied();
        self.choose(picks);
        step.action
    }
}

std::thread_local! {
    /// The notes last copied, for every chart open.
    static KEPT: std::cell::RefCell<Option<Phrase>> = const { std::cell::RefCell::new(None) };
}

/// Whether notes have been copied: there is something to paste.
#[must_use]
pub fn copied() -> bool {
    KEPT.with_borrow(Option::is_some)
}

/// The notes selected copied, cut, or written again after themselves, or
/// those copied before pasted at what is selected. None when it isn't one
/// of these.
fn clipboard(context: &mut Context, action: ChartViewAction) -> Option<Option<ChartAction>> {
    use ChartViewAction as A;
    if context.input.mode().is_input() || context.editing.typing.is_some() {
        return None;
    }
    match action {
        A::ChartCopy | A::ChartCut => {
            let model = context.model.clone()?;
            match notes::copy(&model.score, &context.input.state.picks) {
                Ok(phrase) => {
                    let notes = phrase.notes();
                    KEPT.set(Some(phrase));
                    let out = if action == A::ChartCut {
                        context.change(Change::Delete)
                    } else {
                        None
                    };
                    context.said = Some(format!("{notes} {} copied", if notes == 1 { "note" } else { "notes" }));
                    Some(out)
                }
                Err(why) => {
                    context.said = Some(why);
                    Some(None)
                }
            }
        }
        A::ChartPaste | A::ChartPasteHalf | A::ChartPasteDouble | A::ChartSwap => {
            let picked = context.input.state.picks.first().map(|pick| (pick.pos(), pick.voice));
            let ticks = |bar: u32| context.page.bar(bar).map_or(96, chart::PageBar::beat_ticks);
            let at = match context.editing.selected {
                Selected::Beat { bar, beat } => picked.or(Some((
                    Pos {
                        bar: bar as usize - 1,
                        tick: (beat - 1) * ticks(bar),
                    },
                    0,
                ))),
                Selected::Bar(bar) | Selected::Bars { from: bar, .. } => Some((
                    Pos {
                        bar: bar as usize - 1,
                        tick: 0,
                    },
                    0,
                )),
                _ => None,
            };
            let kept = KEPT.with_borrow(Clone::clone);
            let (Some((at, voice)), Some(phrase)) = (at, &kept) else {
                context.said = Some(
                    if kept.is_none() {
                        "Copy some notes first (Ctrl+C)"
                    } else {
                        "Select where to paste"
                    }
                    .into(),
                );
                return Some(None);
            };
            // What's pasted, and what's kept of what was there (a swap's).
            let phrase = match action {
                A::ChartPasteHalf | A::ChartPasteDouble => phrase.stretched(action == A::ChartPasteDouble).map(|phrase| (phrase, None)),
                A::ChartSwap => context
                    .model
                    .as_ref()
                    .ok_or_else(String::new)
                    .and_then(|model| Ok((phrase.clone(), Some(notes::copy(&model.score, &context.input.state.picks)?)))),
                _ => Ok((phrase.clone(), None)),
            };
            let (phrase, given) = match phrase {
                Ok(phrase) => phrase,
                Err(why) => {
                    context.said = Some(why);
                    return Some(None);
                }
            };
            // On what plays an earlier bar again: that bar.
            let at = context
                .model
                .as_ref()
                .and_then(|model| *model.score.replays.get(at.bar)?)
                .map_or(at, |bar| Pos { bar, ..at });
            let out = context.edit(|picks, score| notes::paste(score, picks, voice, at, &phrase));
            if out.is_some() {
                if let Some(given) = given {
                    KEPT.set(Some(given));
                }
                context.choose_written();
            }
            Some(out)
        }
        A::RepeatNote => repeat(context),
        _ => None,
    }
}

/// The notes selected, or those of the bars selected, written again after
/// themselves and selected there. None with neither selected.
fn repeat(context: &mut Context) -> Option<Option<ChartAction>> {
    let bars = matches!(context.editing.selected, Selected::Bar(_) | Selected::Bars { .. });
    if !bars && !context.has_notes() {
        return None;
    }
    if context.input.state.picks.is_empty() {
        context.said = Some("There are no notes in it to repeat".into());
        return Some(None);
    }
    let out = context.edit(|picks, score| notes::repeat(score, picks));
    if out.is_some() {
        context.choose_written();
    }
    Some(out)
}

/// Every bar taken out that the notes selected fill, or that is selected,
/// when they are several: the last one's edit, those of the others left in
/// [`Context::more`]. All of them or none, with why. None when it's another
/// action, one bar, or part of one.
fn remove_bars(context: &mut Context, action: ChartViewAction) -> Option<Option<ChartAction>> {
    if action != ChartViewAction::ChartRemoveBar || context.input.mode().is_input() || context.editing.typing.is_some() {
        return None;
    }
    let model = context.model.clone()?;
    let picks = &context.input.state.picks;
    let (from, to) = match context.editing.selected {
        Selected::Bars { from, to } => (from.min(to), from.max(to)),
        Selected::Beat { .. } if whole_bars(&model.score, picks) => (picks.first()?.bar as u32 + 1, picks.last()?.bar as u32 + 1),
        _ => return None,
    };
    if from == to {
        return None;
    }
    // The last first: those before it keep their numbers.
    let mut edits = (from..=to).rev().map(|bar| ChartAction::RemoveBar { bar }).collect::<Vec<_>>();
    let tried = edits
        .iter()
        .try_fold(model.text.clone(), |text, edit| chart_editing::edit_text(&text, edit));
    if let Err(why) = tried {
        context.said = Some(why.to_string());
        return Some(None);
    }
    context.more = edits.split_off(1);
    context.editing = Editing {
        selected: Selected::Bar(from),
        typing: None,
    };
    context.pick_bars();
    context.said = None;
    Some(edits.pop())
}

/// `action` on the notes selected in Normal mode: them moved, changed, or
/// others selected instead. None when it isn't theirs: Normal mode's own.
pub fn run(context: &mut Context, action: ChartViewAction) -> Option<Option<ChartAction>> {
    use ChartViewAction as A;
    if let Some(done) = clipboard(context, action) {
        return Some(done);
    }
    if crate::similar::run(context, action).is_some() {
        return Some(None);
    }
    if let Some(done) = crate::regroup::run(context, action).or_else(|| remove_bars(context, action)) {
        return Some(done);
    }
    if context.input.mode().is_input() || context.editing.typing.is_some() || context.input.state.picks.is_empty() {
        return None;
    }
    let model = context.model.clone()?;
    let score = &model.score;
    let picks = &context.input.state.picks;
    let notes_of = notes::picked_notes(score, picks);
    if context.has_notes() {
        let (first, last) = (*picks.first()?, *picks.last()?);
        let to = match action {
            A::StepChart { by } => Some(beside(score, if by >= 0 { last } else { first }, by >= 0)),
            A::StepChartBar { by } => Some(bar_beside(score, if by >= 0 { last } else { first }, by >= 0)),
            A::ChartToFirst => Some(end(score, first.voice, true)),
            A::ChartToLast => Some(end(score, first.voice, false)),
            A::StepQuality { up } => Some(notes::within(score, if up { last } else { first }, up)),
            _ => None,
        };
        if let Some(to) = to {
            // Nothing further that way: what's selected stays.
            if let Some(to) = to {
                // A chord gone to is its top note, as MuseScore's.
                let within = matches!(action, A::StepQuality { .. });
                let to = if within { to } else { notes::top(score, to) };
                context.input.state.pivot = Some(to);
                context.choose(vec![to]);
            }
            context.said = None;
            return Some(None);
        }
        match action {
            A::ExtendChartSelection { .. } | A::ExtendChartSelectionBar { .. } | A::ExtendChartToFirst | A::ExtendChartToLast => {
                // The end that moves is the one away from what was pressed.
                let pivot = context.input.state.pivot.unwrap_or(first);
                let moving = if last.pos() > pivot.pos() { last } else { first };
                let to = match action {
                    A::ExtendChartSelectionBar { by } => Some(bar_end(score, moving, by >= 0)),
                    A::ExtendChartSelection { by } => beside(score, moving, by >= 0),
                    _ => end(score, moving.voice, action == A::ExtendChartToFirst),
                };
                if let Some(to) = to {
                    let picks = only_notes(score, notes::between(score, pivot, to));
                    context.input.state.pivot = Some(pivot);
                    context.choose(picks);
                }
                context.said = None;
                return Some(None);
            }
            // A note's name: note input begins here with it, as MuseScore's;
            // with Shift, it is added to the chord. In a bar with no melody a
            // letter is a chord's.
            A::ChartLetter { .. } | A::AddToChord { .. } if score.bars.get(first.bar).is_some_and(|bar| !bar.written) => return None,
            A::ChartLetter { .. } | A::AddToChord { .. } => return Some(enter(context, &model, first, action)),
            // A whole bar is the bar's own to take out.
            A::ChartRemoveBar if !whole_bars(score, picks) => return Some(context.edit(|picks, score| close_up(score, picks))),
            _ => {}
        }
    } else if notes_of.is_empty() && !(action == A::ChartDelete && has_slashes(score, picks)) {
        // A bar with nothing but rests and chord symbols: a bar. Delete has
        // no more to do to its melody, and doesn't go on to the bar.
        if action == A::ChartDelete && has_melody(score, picks) {
            context.said = Some("Ctrl+Delete removes the bar".into());
            return Some(None);
        }
        return None;
    }
    let of_key = |by: i8| {
        notes_of
            .iter()
            .all(|pitch| (pitch.alter, score.key_alter(pitch.letter)) == (by, by))
    };
    if let A::SetAccidental { by: by @ (-1 | 1) } = action
        && !notes_of.is_empty()
        && of_key(by)
    {
        context.said = Some("The key signature has it already".into());
        return Some(None);
    }
    // The accidental they all have, not the key's own.
    let all = |alter: i8| {
        let mut pitches = notes_of.iter();
        pitches.all(|pitch| pitch.alter == alter && score.key_alter(pitch.letter) != alter)
    };
    let change = match action {
        A::StepPitch { up } => Change::Semitone(up),
        A::StepOctave { up } => Change::Octave(up),
        A::StepDiatonic { up } => Change::Steps(if up { 1 } else { -1 }),
        // Again on a sharp: a double sharp; again on that: the key's.
        A::SetAccidental { by } if by != 0 && all(by.signum()) => Change::Accidental(2 * by.signum()),
        A::SetAccidental { by } => Change::Accidental(if by != 0 && all(2 * by.signum()) {
            2 * by.signum()
        } else {
            by.signum()
        }),
        A::RespellNote => Change::Respell,
        A::ChartDigit { digit } => match Value::from_key(digit) {
            Some(value) => Change::Length(value),
            None => {
                context.said = Some("A chart's notes are a whole note at the longest".into());
                return Some(None);
            }
        },
        A::MakeTuplet { notes } => Change::Tuplet(notes),
        A::ToggleDot => Change::Dot,
        A::DoubleDuration => Change::Double(true),
        A::HalveDuration => Change::Double(false),
        A::LengthenNote => Change::ByDot(true),
        A::ShortenNote => Change::ByDot(false),
        A::ToggleTie => Change::Tie,
        A::ToggleSlur => Change::Slur,
        A::ToggleBeam => Change::Beam,
        A::SetVoice { voice } => Change::Voice(voice.checked_sub(1)?),
        A::ExchangeVoices => Change::ExchangeVoices,
        A::ToggleTenuto => Change::Mark(mark("tenuto")?),
        A::ToggleNoteMark { mark: NoteMark::Cross } => Change::Mark(mark("cross")?),
        A::ToggleNoteMark { mark: NoteMark::Ghost } => Change::Mark(mark("ghost")?),
        A::ToggleNoteMark { mark: NoteMark::Tremolo } => Change::Tremolo,
        A::ToggleNoteMark {
            mark: NoteMark::Staccatissimo,
        } => Change::Mark(mark("staccatissimo")?),
        A::ToggleNoteMark { mark: NoteMark::Fall } => Change::Mark(mark("fall")?),
        A::ToggleNoteMark { mark: NoteMark::Flam } => Change::Mark(mark("flam")?),
        A::ToggleNoteMark { mark: NoteMark::Drag } => Change::Mark(mark("drag")?),
        A::ToggleNoteMark { mark: NoteMark::LetRing } => Change::Mark(mark("let-ring")?),
        A::AddGraceNote => Change::Grace,
        A::FlipStem => Change::FlipStem,
        // The band's stop is a chord's.
        A::ToggleChordMark { articulation } => Change::Mark(mark(mark_name(articulation)?)?),
        A::ChartDelete | A::EnterRest => Change::Delete,
        _ => return None,
    };
    Some(context.change(change))
}

/// Whether a melody is written in one of the bars of `picks`.
fn has_melody(score: &Score, picks: &[Pick]) -> bool {
    let written = |pick: &Pick| score.voice_bars(pick.voice).get(pick.bar).is_some_and(|bar| bar.written);
    picks.iter().any(written)
}

/// Whether one of `picks` is a slash.
fn has_slashes(score: &Score, picks: &[Pick]) -> bool {
    let slash = |pick: &Pick| notes::event_of(score, *pick).is_some_and(|event| event.kind == EventKind::Slash);
    picks.iter().any(slash)
}

/// The mark on a note that is `articulation`; none for the band's stop,
/// which only a chord has.
#[must_use]
pub fn mark_name(articulation: Articulation) -> Option<&'static str> {
    match articulation {
        Articulation::Accent => Some("accent"),
        Articulation::Staccato => Some("staccato"),
        Articulation::Marcato => Some("marcato"),
        Articulation::Fermata => Some("fermata"),
        Articulation::Stop => None,
    }
}

/// The place of the mark called `name` in [`MARKS`].
fn mark(name: &str) -> Option<u8> {
    MARKS.iter().position(|known| *known == name).and_then(|i| u8::try_from(i).ok())
}

/// The note or rest beside `pick`, the chords' slashes passed over.
fn beside(score: &Score, pick: Pick, forward: bool) -> Option<Pick> {
    std::iter::successors(notes::beside(score, pick, forward), |at| notes::beside(score, *at, forward)).find(|at| is_note(score, *at))
}

/// The first note or rest of the bar after `pick`'s; going back, of its own
/// bar, or from there of the one before.
fn bar_beside(score: &Score, pick: Pick, forward: bool) -> Option<Pick> {
    let next = beside(score, pick, forward)?;
    if !forward {
        return Some(bar_end(score, pick, false));
    }
    std::iter::successors(Some(next), |at| beside(score, *at, true)).find(|at| at.bar != pick.bar)
}

/// The last note or rest of `pick`'s bar (its first, going back); from
/// there, the next bar's.
fn bar_end(score: &Score, pick: Pick, forward: bool) -> Pick {
    let Some(next) = beside(score, pick, forward) else { return pick };
    std::iter::successors(Some(next), |at| beside(score, *at, forward))
        .take_while(|at| at.bar == next.bar)
        .last()
        .unwrap_or(next)
}

/// `voice`'s first note or rest, or its last.
fn end(score: &Score, voice: u8, first: bool) -> Option<Pick> {
    let bars = score.voice_bars(voice).len();
    let mut all = only_notes(score, notes::in_bars(score, 0, bars.saturating_sub(1)))
        .into_iter()
        .filter(|pick| pick.voice == voice);
    if first { all.next() } else { all.next_back() }
}

/// `input` ready for an input mode begun on the note `at`: there, on its
/// voice, entering notes as long as it is.
#[must_use]
pub fn entering(input: &modes::Input, model: Option<&Model>, at: Pick) -> modes::Input {
    let mut input = input.clone();
    // A bar's whole rest is no length to go on with (MuseScore's neither).
    let whole_bar = |event: &Event| {
        matches!(event.kind, EventKind::Rest)
            && model.is_some_and(|m| m.score.bars.get(at.bar).is_some_and(|bar| event.duration.ticks() == bar.length))
    };
    if let Some(event) = model
        .and_then(|model| notes::event_of(&model.score, at))
        .filter(|event| !whole_bar(event))
    {
        input.state.duration = Duration {
            dots: event.duration.dots,
            ..Duration::new(event.duration.value)
        };
    }
    input.state.voice = at.voice;
    input.state.cursor = at.pos();
    input.state.selected = Some(at.pos());
    input
}

/// Note input begun at `at`, and `action` (a note's name) its first key. A
/// note added to the chord there leaves the cursor after it.
fn enter(context: &mut Context, model: &Model, at: Pick, action: ChartViewAction) -> Option<ChartAction> {
    let entered = modes::run(model, &entering(&context.input, Some(model), at), ChartViewAction::NoteInputByName)?;
    let mut step = modes::run(model, &entered.input, action)?;
    if matches!(action, ChartViewAction::AddToChord { .. }) && step.action.is_some() {
        step.input.state.cursor = notes::end_of(&model.score, at);
    }
    context.take(step)
}

#[cfg(test)]
mod tests;
