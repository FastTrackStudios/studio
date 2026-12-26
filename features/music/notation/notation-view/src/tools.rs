//! The chart's editing as a tool of the shared tool interface (#1138):
//! `keyflow.chart`, Normal mode and the note input modes in one tool, as
//! MuseScore's modes are states of one editor. What it does is the pure
//! gestures ([`crate::gesture`]) and steps ([`crate::modes`]); this is how
//! they meet the host: presses and keys in as `tool::Input`, edits out as
//! `Out::Commit` of chart actions, the selection, caret and what is typed
//! drawn as its marks (the look's `notation.*` pages).
//!
//! The chart view arms this tool (`Host::arm`): it has the keys whenever no
//! gesture holds the input, stays armed across its commits, and Escape is
//! its own (out of what is typed, out of note input, then the selection);
//! it never says it's done. A step that only moves the selection or the
//! mode answers `Out::Nothing`, the view reading the new state from the
//! shared context.

use std::cell::RefCell;
use std::rc::Rc;

use chart::{ChartAction, ChartPage, ChartViewAction};
use keyflow_lang::edit::{Change, Mode, Pick, Put, Target};
use tool::{Button, Geometry, Input, Mark, Out, Point, Rect, Tool, Value};

use crate::gesture::{self, Editing, Selected};
use crate::keys::{self, Held};
use crate::marked;
use crate::modes::{self, Input as NoteInput, Model};
use crate::picks::{self, Drag};
use crate::shadow::{self, Shadow};
use crate::syllables;
use crate::symbols;

/// The tool's id.
pub const ID: &str = "keyflow.chart";

/// The kinds of anchor a press lands on.
pub const PRESSABLE: &[&str] = &[
    "bar",
    "beat",
    "chord",
    "note",
    "rest",
    "cue",
    "text",
    "dynamic",
    "mark",
    "section",
    "lyrics",
    "measure-number",
];

/// What the tool works over and where it is, shared with the view: the
/// view keeps `page` and `model` current; the tool keeps the rest.
#[derive(Default)]
pub struct Context {
    /// The chart as its page reads it (beats, what's pushed, names).
    pub page: ChartPage,
    /// The chart as note input reads it, when its text reads.
    pub model: Option<Rc<Model>>,
    /// The chart as written, bar for bar this one, while the page shows it
    /// at another pitch: what's copied is what's there.
    pub written: Option<Rc<Model>>,
    /// Normal mode's selection and what's typed.
    pub editing: Editing,
    /// The bar a reach over bars began at ([`Context::reach_bars`]): it
    /// stays, the other end moves.
    pub bar_pivot: Option<u32>,
    /// The note input modes' state.
    pub input: NoteInput,
    /// What the last input couldn't do, or should be told.
    pub said: Option<String>,
    /// What the pointer is over.
    pub hovered: Selected,
    /// Where the pointer is over the page, none away from it (the view's).
    pub pointer: Option<Point>,
    /// What a drag is doing, until its release.
    pub dragging: Option<Drag>,
    /// The mark selected alone, on the bar selected ([`Context::marked`]).
    pub marked: Option<crate::marked::Marked>,
    /// The last input entered what was already there: nothing to write, and
    /// heard all the same.
    pub entered_again: bool,
    /// The words the page draws, and which is selected.
    pub words: std::sync::Arc<[crate::engraving::Word]>,
    pub word: Option<syllables::Spot>,
    /// The rest of an edit that is several (bars taken out), after the one
    /// given back: whoever does that one takes these too.
    pub more: Vec<ChartAction>,
    /// How often an edit made elsewhere moved the bars ([`Context::renumber`]).
    pub renumbered: u32,
}

impl Context {
    /// The chart notes and symbols are copied from.
    pub(crate) fn copied_from(&self) -> Option<&Rc<Model>> {
        self.written.as_ref().or(self.model.as_ref())
    }

    /// The scale where the input is; where the selection is, in Normal mode.
    #[must_use]
    pub(crate) fn scale(&self) -> keyflow_lang::edit::Scale {
        let state = &self.input.state;
        let picked = state.picks.first().map(|pick| pick.bar);
        let selected = self.editing.selected.bar().map(|bar| bar.saturating_sub(1) as usize);
        let bar = if state.mode.is_input() { None } else { picked.or(selected) }.unwrap_or(state.cursor.bar);
        self.model.as_ref().map(|model| model.score.scale_at(bar)).unwrap_or_default()
    }

    /// Whether note input's cursor is at its bar's end: the chart's last, full.
    fn is_past_the_bar(&self) -> bool {
        let at = self.input.state.cursor;
        let bar = self.model.as_ref().and_then(|model| model.score.bars.get(at.bar));
        bar.is_some_and(|bar| at.tick >= bar.length)
    }

    /// What the note in hand is called, in note input.
    #[must_use]
    pub(crate) fn hand(&self) -> Option<String> {
        let model = self.model.as_ref().filter(|_| self.input.mode().is_input())?;
        self.input.state.hand_name(&model.score)
    }

    /// The note a click at `at` enters, in note input: what the page shows
    /// under the pointer, and what a press puts. None where a press does
    /// something else: while chord symbols are entered (from the keys, a
    /// press moving the cursor), while something is typed, and while
    /// re-pitching (from the keys alone).
    #[must_use]
    pub fn shadow(&self, geometry: &Geometry, at: Point) -> Option<Shadow> {
        // By degree the keys say the pitch: a press takes what's there in hand.
        if self.input.state.by_degree.is_some() {
            return None;
        }
        self.rested(geometry, at)
    }

    /// The note a finger resting at `at` puts, in note input: by degree too,
    /// where a tap only takes what's there in hand.
    #[must_use]
    pub fn rested(&self, geometry: &Geometry, at: Point) -> Option<Shadow> {
        let state = &self.input.state;
        let notes = matches!(state.mode, Mode::NoteName | Mode::Duration) && state.target == Target::Notes;
        if !notes || state.by_degree == Some(keyflow_lang::edit::Kind::Rhythms) || state.repitch || self.editing.typing.is_some() {
            return None;
        }
        shadow::under(geometry, self.model.as_ref()?, &self.input, at)
    }
}

/// The context's handle.
pub type Shared = Rc<RefCell<Context>>;

/// The chart's tool.
pub struct ChartTool {
    context: Shared,
    /// A section's label pressed, until the release.
    label: Option<String>,
    /// A chord symbol pressed, until the release.
    symbol: Option<symbols::Grabbed>,
    /// A press in Normal mode a drag may come of, until the release.
    pressed: Option<Pressed>,
    /// The bars' numbers these were pressed by ([`Context::renumbered`]).
    renumbered: u32,
}

/// Where a drag starts: on a note, which moves the notes selected, or away
/// from any, which draws a box.
struct Pressed {
    at: Point,
    /// The note pressed, and a staff step's height there in pixels.
    note: Option<(Pick, f64)>,
    /// The note pressed was one of several selected: they stay selected, to
    /// be dragged, and it alone is once let go undragged.
    one_of_many: bool,
    /// What was selected before the press: a drag cancelled is back there.
    before: (Editing, Vec<Pick>),
    /// What a box adds to (Shift or Ctrl held), else nothing.
    adding: Vec<Pick>,
}

/// How far the pointer goes before a press is a drag, pixels: a click with a
/// shaking hand moves nothing.
const DRAG_FROM: f64 = 4.0;

/// How far across it goes before notes are carried to another place: less is
/// a note dragged up or down by a hand that isn't straight.
const SIDEWAYS_FROM: f64 = 12.0;

impl ChartTool {
    pub fn new(context: Shared) -> ChartTool {
        ChartTool {
            context,
            label: None,
            symbol: None,
            pressed: None,
            renumbered: 0,
        }
    }

    /// The status line: the mode, the selection, what is typed.
    pub fn status(context: &Context) -> String {
        match (&context.said, &context.model) {
            (Some(said), _) => said.clone(),
            _ if let Some(sung) = syllables::status(context) => sung,
            // A field open in note input (a chord retyped): what's typed.
            (None, Some(_)) if context.input.mode().is_input() && context.editing.typing.is_some() => {
                let typing = context.editing.typing.as_ref().expect("checked");
                let typed = if typing.selected {
                    format!("[{}] (selected: typing replaces it)", typing.text)
                } else {
                    typing.text.clone()
                };
                format!("Typing the {}: {typed} · Enter writes it, Esc leaves it", typing.entry.name())
            }
            (None, Some(model)) if context.input.mode().is_input() => modes::status(model, &context.input),
            _ if context.editing.typing.is_none() && context.has_notes() => {
                // Dragged: what the notes would be let go here.
                let now = match context.dragging {
                    Some(Drag::Notes { by, .. }) => context.dragged(by),
                    Some(Drag::Carry { to, copy, .. }) => {
                        let does = if copy { "Copy" } else { "Move" };
                        Some(format!(
                            "{does} to {}",
                            gesture::position_at(&context.page, to.bar as u32 + 1, to.tick)
                        ))
                    }
                    _ => context.described(),
                };
                format!(
                    "Normal mode · {}",
                    now.unwrap_or_else(|| gesture::status(&context.page, &context.editing))
                )
            }
            _ if context.editing.typing.is_none() && context.marked().is_some() => {
                format!(
                    "Normal mode · {}",
                    context.marked().map(crate::marked::Marked::said).unwrap_or_default()
                )
            }
            _ => format!("Normal mode · {}", gesture::status(&context.page, &context.editing)),
        }
    }

    /// The result of one step: its edit committed (the tool stays armed),
    /// else nothing to write.
    fn after(&self, action: Option<ChartAction>) -> Out<ChartAction> {
        match action {
            Some(action) => Out::Commit(std::iter::once(action).chain(self.context.borrow_mut().more.drain(..)).collect()),
            None => Out::Nothing,
        }
    }

    /// The pointer at `at` with the button down: once it has gone far
    /// enough, the notes moved with it, a staff step at a time, or a box
    /// drawn to it and what's in it selected.
    fn drag(&mut self, geometry: &Geometry, at: Point, held: Held) {
        let Some(pressed) = &self.pressed else { return };
        let (across, up) = (at.x - pressed.at.x, pressed.at.y - at.y);
        let mut context = self.context.borrow_mut();
        if context.dragging.is_none() && across.hypot(up) < DRAG_FROM {
            return;
        }
        match pressed.note {
            // Sideways, to another place in the music: the phrase goes there.
            Some((note, _))
                if across.abs() > SIDEWAYS_FROM.max(up.abs())
                    && let Some((to, line)) = context.place_under(geometry, note, at).filter(|(to, _)| *to != note.pos()) =>
            {
                context.dragging = Some(Drag::Carry {
                    from: note.pos(),
                    to,
                    copy: held.ctrl,
                    line,
                });
            }
            Some((_, step)) if step > 0.0 => {
                context.dragging = Some(Drag::Notes {
                    by: (up / step).round() as i32,
                    step,
                })
            }
            Some(_) => {}
            None => {
                let Some(model) = context.model.clone() else { return };
                let rect = Rect {
                    x: at.x.min(pressed.at.x),
                    y: at.y.min(pressed.at.y),
                    w: across.abs(),
                    h: up.abs(),
                };
                let mut picks = picks::boxed(geometry, &model.score, rect);
                picks.extend(&pressed.adding);
                keyflow_lang::edit::notes::settle(&model.score, &mut picks);
                context.dragging = Some(Drag::Box(rect));
                context.input.state.pivot = picks.first().copied();
                context.choose(picks);
            }
        }
    }

    /// A key (`name`, `held`) as a view with no keymap reads it: typed
    /// into what's being typed, else its action ([`keys::action_for`]).
    pub fn key(&mut self, name: &str, held: Held) -> Out<ChartAction> {
        let mut context = self.context.borrow_mut();
        let field = keys::field_key(name, held).filter(|_| context.is_typing());
        let action = if let Some(name) = field {
            typed(&mut context, name)
        } else {
            match keys::action_for(name, held) {
                Some(action) => run(&mut context, action),
                None => None,
            }
        };
        drop(context);
        self.after(action)
    }
}

impl Context {
    /// Whether something is being typed: a chord, a key, words, a name in
    /// Normal mode, or Keyflow in the syntax mode. Its keys are the field's
    /// ([`keys::is_typing`]).
    pub fn is_typing(&self) -> bool {
        self.editing.typing.is_some() || self.input.mode() == keyflow_lang::edit::Mode::Syntax
    }
}

/// `key` typed into what's being typed: the syntax mode's, else Normal
/// mode's field. The edit it makes, if any. Escape ends the typing and keeps
/// what is typed, as Enter does; blank, or what can't be written, is dropped.
pub fn typed(context: &mut Context, key: &str) -> Option<ChartAction> {
    if key == "Escape" {
        let action = leave(context);
        if action.is_some() || context.editing.typing.is_none() && context.input.mode() != keyflow_lang::edit::Mode::Syntax {
            return action;
        }
    }
    field_key(context, key)
}

/// The field left with what is typed in it kept: the edit it makes. It stays
/// open when nothing is typed, or nothing that can be written.
fn leave(context: &mut Context) -> Option<ChartAction> {
    let typing = context.editing.typing.as_ref()?;
    if typing.selected || typing.text.trim().is_empty() {
        return None;
    }
    let action = field_key(context, "Enter");
    if context.editing.typing.is_some() {
        context.said = None;
    }
    action
}

fn field_key(context: &mut Context, key: &str) -> Option<ChartAction> {
    if let Some(done) = syllables::typed(context, key) {
        return done;
    }
    // Only a chord's field has a place before it.
    let plain = if key == keys::BACK { " " } else { key };
    if let Some(model) = context.model.clone()
        && let Some(step) = modes::typed(&model, &context.input, plain)
    {
        return context.take(step);
    }
    if let Some(done) = marked::typed(context, plain) {
        return done;
    }
    let typing = context.editing.typing.clone()?;
    if typing.entry == gesture::Entry::Frets && key == "Enter" {
        return context.put_frets(&typing.text);
    }
    // A chord retyped in note input: Enter writes it, its length kept.
    if typing.entry == gesture::Entry::Retype
        && key == "Enter"
        && let Some(model) = context.model.clone()
    {
        let chord = typing.text.trim();
        if !chord.is_empty() && !chart::is_chord(chord) {
            context.said = Some(chart::ChartRefusal::NotAChord { chord: chord.to_owned() }.to_string());
            return None;
        }
        let step = modes::retype(&model, &context.input, chord);
        context.editing.typing = None;
        return context.take(step);
    }
    let out = gesture::typing(&context.page, &context.editing, &typing, key);
    // What can't be written stays in the field, with why: never dropped.
    if let Some(Err(why)) = out.action.as_ref().map(|action| context.page.check(action)) {
        context.said = Some(why.to_string());
        return None;
    }
    context.editing = out.editing;
    context.more.extend(out.then);
    context.said = None;
    out.action
}

/// A chart view's action (a key the keymap bound, `session do
/// chart_view.…`): the note input modes first, unless Normal mode is
/// typing something, then Normal mode's. The edit it makes, if any, and
/// after it those left in [`Context::more`].
pub fn run(context: &mut Context, action: ChartViewAction) -> Option<ChartAction> {
    context.entered_again = false;
    // Out of note input a length is its digit.
    let action = match action {
        ChartViewAction::ChooseLength { digit } if !context.input.mode().is_input() => ChartViewAction::ChartDigit { digit },
        other => other,
    };
    // The mark selected, first: taken off, or typed again.
    if let Some(done) = marked::run(context, action) {
        return done;
    }
    // A word selected, or a syllable's field.
    if let Some(done) = syllables::run(context, action) {
        return done;
    }
    // The chord symbol or notes selected, first: them changed, or others selected.
    if let Some(done) = symbols::run(context, action).or_else(|| picks::run(context, action)) {
        return done;
    }
    // The chords selected: their bars' rhythm, or a kick on a beat.
    if let Some(done) = crate::rhythm::run(context, action) {
        return done;
    }
    let typing = context.editing.typing.is_some();
    let was_input = context.input.mode().is_input();
    // Into an input mode from a selection: the input starts there.
    let mut entering = context.input.clone();
    if context.has_notes() {
        entering = picks::entering(&entering, context.model.as_deref(), context.input.state.picks[0]);
    } else if !was_input && let Some((bar, tick)) = start_of(context.editing.selected, &context.page) {
        // The input's cursor, and what it acts on (a chord's quality
        // stepped, say), is the selection's.
        let at = keyflow_lang::edit::Pos {
            bar: bar as usize - 1,
            tick,
        };
        entering.state.cursor = at;
        // A bar's notes picked with it aren't notes selected.
        entering.state.picks.clear();
        entering.state.selected = Some(at);
    }
    let model = context.model.clone();
    // Ctrl+K in note input: the selected chord symbol typed again.
    if action == ChartViewAction::TypeChord
        && context.input.mode().is_input()
        && let Some(model) = model.as_deref()
    {
        let had = modes::selected_symbol(model, &context.input).unwrap_or_default();
        context.editing.typing = gesture::Typing::new(gesture::Entry::Retype, &had);
        return None;
    }
    if let Some(step) = model
        .as_deref()
        .filter(|_| !typing)
        .and_then(|model| modes::run(model, &entering, action))
    {
        let from = context.input.state.cursor;
        let edit = context.take(step);
        // Entered by its name over the same: the place moved on, no more.
        context.entered_again = edit.is_none()
            && matches!(action, ChartViewAction::ChartLetter { .. } | ChartViewAction::EnterDegree { .. } | ChartViewAction::EnterShape { .. })
            && matches!(context.input.mode(), Mode::NoteName)
            && context.input.state.cursor != from;
        if was_input && !context.input.mode().is_input() {
            context.leave_input();
        }
        return edit;
    }
    if context.reach_bars(action) {
        return None;
    }
    if action == ChartViewAction::TypeFrets {
        context.open_frets();
        return None;
    }
    let out = gesture::run(&context.page, &context.editing, action);
    context.said = if typing || out.action.is_some() {
        None
    } else {
        why_nothing(action, was_input).map(Into::into)
    };
    context.editing = out.editing;
    context.pick_bars();
    out.action
}

/// Why `action`, a note's or a chord's, did nothing to what's selected; None
/// for one that says nothing.
#[must_use]
pub fn why_nothing(action: ChartViewAction, in_input: bool) -> Option<&'static str> {
    use ChartViewAction as A;
    match action {
        A::ToggleSlur | A::ToggleTenuto | A::ToggleNoteMark { .. } | A::AddGraceNote | A::FlipStem if in_input => {
            Some("Leave note input (Esc) and select the notes first")
        }
        A::ToggleChordMark { .. } if in_input => Some("Leave note input (Esc) and select the chord's beat first"),
        A::ToggleChordMark { .. } => Some("This mark is a chord's: select the beat of a chord first"),
        A::AddInterval { .. } if !in_input => Some("An interval goes on the note just entered: press N first"),
        A::EnterSpace => Some("A silent space is entered in note input: press N first"),
        A::ToggleTie
        | A::ToggleSlur
        | A::ToggleTenuto
        | A::ToggleNoteMark { .. }
        | A::AddGraceNote
        | A::FlipStem
        | A::ToggleDot
        | A::EnterRest
        | A::MakeTuplet { .. }
        | A::SetAccidental { .. }
        | A::RegroupRhythms
        | A::ExtendToNextNote => Some("Select a note first"),
        _ => None,
    }
}

impl Tool for ChartTool {
    type Action = ChartAction;

    fn id(&self) -> &str {
        ID
    }

    fn marks(&self, geometry: &Geometry) -> Vec<Mark> {
        let context = self.context.borrow();
        let mut marks = Vec::new();
        if !context.input.mode().is_input() {
            // The notes selected, where a drag has them.
            if let Some(model) = context.model.as_ref().filter(|_| context.has_notes()) {
                let up = match context.dragging {
                    Some(Drag::Notes { by, step }) => f64::from(by) * step,
                    _ => 0.0,
                };
                for anchor in picks::drawn(geometry, &model.score, &context.input.state.picks) {
                    let rect = Rect {
                        y: anchor.rect.y - up,
                        ..anchor.rect
                    };
                    marks.push(mark(
                        &format!("selected-{}", anchor.id.as_str()),
                        "notation.selection",
                        rect,
                        vec![("person.is_me".into(), Value::Flag(true))],
                    ));
                }
            }
            let marked = context.marked_at(geometry);
            for (id, rect) in &marked {
                marks.push(mark(
                    &format!("selected-{id}"),
                    "notation.selection",
                    *rect,
                    vec![("person.is_me".into(), Value::Flag(true))],
                ));
            }
            for bar in context.editing.selected.bars().into_iter().filter(|_| marked.is_empty()) {
                if let Some(anchor) = geometry.get(&format!("bar:{bar}")) {
                    marks.push(mark(
                        &format!("selected-{bar}"),
                        "notation.selection",
                        anchor.rect,
                        vec![("person.is_me".into(), Value::Flag(true))],
                    ));
                }
            }
        }
        // Duration mode's keys change the note in hand: it is seen.
        if context.input.state.by_degree.is_some()
            && let Some(at) = context.input.state.selected.filter(|_| context.hand().is_some())
        {
            let (bar, tick) = modes::place(at);
            let symbols = || {
                let on = |chord: &&tool::Anchor| chord.num("bar") as u32 == bar && (chord.num("tick") - f64::from(tick)).abs() < 0.5;
                geometry.of_kind("chord").filter(on).map(|chord| chord.id.to_string()).collect()
            };
            let ids: Vec<String> = match context.input.state.target {
                Target::Chords => symbols(),
                Target::Notes => gesture::written_at(geometry, bar, f64::from(tick)),
            };
            for id in ids {
                if let Some(anchor) = geometry.get(&id) {
                    marks.push(mark(
                        &format!("selected-{id}"),
                        "notation.selection",
                        anchor.rect,
                        vec![("person.is_me".into(), Value::Flag(true))],
                    ));
                }
            }
        }
        if let Some(rect) = syllables::selected_rect(&context) {
            marks.push(mark(
                syllables::MARK,
                "notation.selection",
                rect,
                vec![("person.is_me".into(), Value::Flag(true))],
            ));
        }
        // A note selected is its own mark: no caret at its beat.
        if !context.has_notes()
            && let Some(caret) = caret_of(geometry, &context.editing, &context.input, context.is_past_the_bar())
        {
            let typing = context.editing.typing.is_some() || context.input.mode().is_input();
            marks.push(mark("caret", "notation.caret", caret, vec![("typing".into(), Value::Flag(typing))]));
            if let Some(typed) = typed_of(&context.editing, &context.input) {
                let replaced = context.editing.typing.as_ref().is_some_and(|typing| typing.selected);
                let width = 60.0_f64.max(9.0 * typed.chars().count() as f64 + 24.0);
                // A syllable is typed where it's sung, under the staff.
                let caret = syllables::field_at(geometry, &context, caret).unwrap_or(caret);
                marks.push(mark(
                    "typing",
                    "notation.typing",
                    Rect {
                        x: caret.x,
                        y: caret.y - 30.0,
                        w: width,
                        h: 26.0,
                    },
                    vec![
                        ("typed".into(), Value::Text(typed.into())),
                        ("replaced".into(), Value::Flag(replaced)),
                    ],
                ));
            }
        }
        marks
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<ChartAction> {
        // What was pressed isn't where it was: let go of, nothing done.
        let renumbered = self.context.borrow().renumbered;
        if renumbered != std::mem::replace(&mut self.renumbered, renumbered) {
            (self.label, self.symbol, self.pressed) = (None, None, None);
            self.context.borrow_mut().dragging = None;
        }
        // A press away from what's being typed writes it first.
        if matches!(input, Input::Press { .. }) {
            let mut context = self.context.borrow_mut();
            let retyped = context
                .editing
                .typing
                .as_ref()
                .is_some_and(|typing| typing.entry == gesture::Entry::Retype);
            let left = syllables::leave(&mut context).or_else(|| leave(&mut context));
            drop(context);
            if let Some(written) = left {
                let mut edits = vec![written];
                edits.append(&mut self.context.borrow_mut().more);
                // Note input's own press would be on the bars before the edit.
                if retyped {
                    return Out::Commit(edits);
                }
                if let Out::Commit(more) = self.input(geometry, input) {
                    edits.extend(more);
                }
                return Out::Commit(edits);
            }
        }
        match input {
            Input::Press {
                at,
                anchors,
                held,
                button,
                clicks,
                ..
            } => {
                let held = held_of(*held);
                let under: Vec<&str> = anchors
                    .iter()
                    .map(String::as_str)
                    .filter(|id| geometry.get(id).is_some_and(|a| PRESSABLE.contains(&a.kind.as_str())))
                    .collect();
                let under = if under.is_empty() {
                    off_the_staff(geometry, *at).into_iter().collect()
                } else {
                    under
                };
                let mut context = self.context.borrow_mut();
                if let Some((shadow, model)) = context.shadow(geometry, *at).zip(context.model.clone()) {
                    // On the staff in note input: MuseScore's clicks.
                    let how = match button {
                        Button::Right => Put::Remove,
                        Button::Left if held.ctrl => Put::Insert,
                        Button::Left if held.shift => Put::Replace,
                        Button::Left => Put::Add,
                        _ => return Out::Nothing,
                    };
                    let step = modes::put(&model, &context.input, shadow.at, shadow.step, how);
                    let edit = context.take(step);
                    drop(context);
                    return self.after(edit);
                }
                if context.input.mode().is_input() {
                    // Elsewhere in note input a press moves the cursor to the place pressed.
                    let place = under
                        .iter()
                        .find_map(|id| geometry.get(id))
                        .filter(|a| a.num("bar") > 0.0 || a.kind == "bar");
                    let model = context.model.clone();
                    if let (Some(model), Some(anchor)) = (model, place) {
                        let bar = if anchor.kind == "bar" {
                            anchor.num("number")
                        } else {
                            anchor.num("bar")
                        } as u32;
                        if let Some(step) = modes::press(&model, &context.input, modes::pos(&model.score, bar, anchor.num("tick") as i32)) {
                            let edit = context.take(step);
                            drop(context);
                            return self.after(edit);
                        }
                    }
                    drop(context);
                    return Out::Nothing;
                }
                if syllables::press(&mut context, *at, *clicks) {
                    return Out::Nothing;
                }
                let before = (context.editing.clone(), context.input.state.picks.clone());
                let model = context.model.clone();
                let note = model.as_ref().and_then(|model| picks::at(geometry, &model.score, *at));
                if let (Some(model), Some((pick, rect))) = (&model, note) {
                    context.said = None;
                    // A double-click's second press: the first selected it.
                    if *clicks >= 2 {
                        return Out::Nothing;
                    }
                    let one_of_many = !held.shift
                        && !held.ctrl
                        && context.input.state.picks.len() > 1
                        && context.input.state.picks.iter().any(|had| had.covers(pick));
                    if !one_of_many {
                        context.press_note(model, pick, held);
                    }
                    if *button == Button::Left {
                        // A rest has nowhere to be dragged.
                        let step = if picks::is_pitched(&model.score, pick) { rect.h / 2.0 } else { 0.0 };
                        self.pressed = Some(Pressed {
                            at: *at,
                            note: Some((pick, step)),
                            one_of_many,
                            before,
                            adding: Vec::new(),
                        });
                    }
                    return Out::Nothing;
                }
                if let Some(mark) = marked::at(geometry, &context.page, model.as_deref(), *at).filter(|_| !held.shift && !held.ctrl) {
                    context.press_mark(mark, *clicks >= 2);
                    return Out::Nothing;
                }
                context.marked = None;
                context.editing = gesture::press(geometry, &context.editing, &under, held);
                context.pick_bars();
                let plain = *button == Button::Left && *clicks < 2 && !held.shift && !held.ctrl;
                self.symbol = if plain { context.grab(geometry, &under, *at) } else { None };
                if *button == Button::Left && *clicks < 2 && self.symbol.is_none() && !under.iter().any(|id| id.starts_with("section:")) {
                    let adding = if held.shift || held.ctrl { before.1.clone() } else { Vec::new() };
                    self.pressed = Some(Pressed {
                        at: *at,
                        note: None,
                        one_of_many: false,
                        before,
                        adding,
                    });
                }
                // A second click on a selected section's label has already
                // begun its rename (typed fresh, replacing the name); the
                // double-click edit is for what the press only selected.
                if *clicks >= 2 && context.editing.typing.is_none() {
                    context.editing = gesture::double(&context.page, &context.editing);
                }
                context.said = None;
                self.label = under.iter().find(|id| id.starts_with("section:")).map(|id| (*id).to_owned());
                Out::Nothing
            }
            Input::Release { at, .. } => {
                if let Some(pressed) = self.pressed.take() {
                    let mut context = self.context.borrow_mut();
                    let action = match (context.dragging.take(), pressed.note) {
                        (Some(Drag::Notes { by, .. }), _) if by != 0 => context.change(Change::Steps(by)),
                        (Some(Drag::Carry { from, to, copy, .. }), _) => context.carry(from, to, copy),
                        // Let go undragged: the one pressed alone.
                        (None, Some((pick, _))) if pressed.one_of_many => {
                            context.input.state.pivot = Some(pick);
                            context.choose(vec![pick]);
                            None
                        }
                        _ => None,
                    };
                    drop(context);
                    return self.after(action);
                }
                if let Some(symbol) = self.symbol.take() {
                    let action = self.context.borrow_mut().let_go(geometry, symbol, *at);
                    return self.after(action);
                }
                let Some(from) = self.label.take() else { return Out::Nothing };
                let under: Vec<String> = geometry.at(*at).into_iter().map(|a| a.id.to_string()).collect();
                let ids: Vec<&str> = under.iter().map(String::as_str).collect();
                match gesture::drop(geometry, &from, &ids) {
                    Some(action) => {
                        self.context.borrow_mut().editing = Editing::default();
                        Out::Commit(vec![action])
                    }
                    None => Out::Nothing,
                }
            }
            Input::Key { name, held } => self.key(name, held_of(*held)),
            Input::Cancel => {
                let mut context = self.context.borrow_mut();
                // A drag under way: as it was before it.
                if let Some(pressed) = self.pressed.take()
                    && context.dragging.take().is_some()
                {
                    (context.editing, context.input.state.picks) = pressed.before;
                    return Out::Cancel;
                }
                // Escape: out of what is typed, the input mode, the selection.
                context.editing = Editing::default();
                context.word = None;
                context.pick_bars();
                if let Some(model) = context.model.clone() {
                    let input = context.input.clone();
                    context.input = modes::run(&model, &input, ChartViewAction::LeaveChartInput).map_or(input, |step| step.input);
                }
                (self.label, self.symbol) = (None, None);
                Out::Cancel
            }
            Input::Hover { at, anchors, .. } => {
                {
                    // In note input the note to enter is what is hovered.
                    let mut context = self.context.borrow_mut();
                    if context.shadow(geometry, *at).is_some() {
                        context.hovered = Selected::Nothing;
                        return Out::Cursor("default".into());
                    }
                }
                let under: Vec<&str> = anchors.iter().map(|id| id.as_str()).collect();
                self.context.borrow_mut().hovered = gesture::picked(geometry, &under);
                let on_a_mark = || {
                    let context = self.context.borrow();
                    marked::at(geometry, &context.page, context.model.as_deref(), *at).is_some()
                };
                if anchors
                    .iter()
                    .any(|id| geometry.get(id).is_some_and(|a| PRESSABLE.contains(&a.kind.as_str())))
                    || on_a_mark()
                {
                    Out::Cursor("pointer".into())
                } else {
                    Out::Nothing
                }
            }
            Input::Move { at, held } => {
                self.drag(geometry, *at, held_of(*held));
                Out::Nothing
            }
            Input::Wheel { .. } => Out::Nothing,
        }
    }
}

fn mark(name: &str, page: &str, rect: Rect, fields: Vec<(String, Value)>) -> Mark {
    Mark {
        name: name.into(),
        page: page.into(),
        rect,
        fields,
        hit: None,
    }
}

/// The interface's keys held, as the input modes read them (⌘ is Ctrl).
pub fn held_of(held: tool::Held) -> Held {
    Held {
        shift: held.shift,
        ctrl: held.ctrl || held.meta,
        alt: held.alt,
    }
}

/// Where an input mode entered from `selected` starts: its bar (from 1)
/// and the tick of its beat (keyflow's).
pub(crate) fn start_of(selected: Selected, page: &ChartPage) -> Option<(u32, u32)> {
    let (bar, beat) = match selected {
        Selected::Nothing | Selected::Section(_) => return None,
        Selected::Beat { bar, beat } => (bar, beat),
        Selected::Bar(bar) | Selected::Bars { from: bar, .. } => (bar, 1),
    };
    let per_beat = page.bar(bar).map_or(chart::TICKS_PER_WHOLE / 4, chart::PageBar::beat_ticks);
    Some((bar, (beat - 1) * per_beat))
}

/// Where the caret is: the input's cursor in an input mode, else the
/// selected beat, or where something is typed (a bar, a section's label).
/// `full`: the input's cursor is past its bar's last beat.
fn caret_of(geometry: &Geometry, editing: &Editing, input: &NoteInput, full: bool) -> Option<Rect> {
    if input.mode().is_input() {
        let (bar, tick) = modes::place(input.state.cursor);
        // Text is written from its bar's start, wherever in it the cursor is.
        let text = input.mode() == keyflow_lang::edit::Mode::Syntax;
        let (tick, full) = if text { (0, false) } else { (tick, full) };
        let rect = slot_at(geometry, bar, |slot| slot.num("tick") >= f64::from(tick) - 1e-6)?;
        // The chart's last bar full: after its last note, not on it.
        let end = geometry
            .get(&format!("bar:{bar}"))
            .map(|bar| bar.rect.x + bar.rect.w)
            .filter(|_| full);
        return Some(end.map_or(rect, |x| Rect { x, w: 0.0, ..rect }));
    }
    if let Some((bar, tick)) = syllables::place(editing) {
        return slot_at(geometry, bar, |slot| slot.num("tick") >= tick - 1.0);
    }
    match (editing.selected, editing.typing.is_some()) {
        (Selected::Beat { bar, beat }, _) => slot_at(geometry, bar, |slot| slot.num("beat") >= f64::from(beat) - 1e-6),
        (Selected::Bar(bar), true) => slot_at(geometry, bar, |_| true),
        (Selected::Section(n), true) => geometry.get(&format!("section:{n}")).map(|a| a.rect),
        _ => None,
    }
}

/// What is being typed: a chord, a key, words or a name in Normal mode,
/// the syntax in the syntax mode, with the one caret where the next key goes (a word under the staff has it
/// where it is in the word).
pub(crate) fn typed_of(editing: &Editing, input: &NoteInput) -> Option<String> {
    match input.mode() {
        keyflow_lang::edit::Mode::Syntax => Some(format!("{}▏", input.typed)),
        mode if mode.is_input() => None,
        _ => syllables::shown(editing).or_else(|| {
            editing.typing.as_ref().map(|typed| {
                if typed.selected {
                    typed.text.clone()
                } else {
                    format!("{}▏", typed.text)
                }
            })
        }),
    }
}

/// How far over or under a staff a press is still on it, in staff heights.
const OFF_THE_STAFF: f64 = 0.3;

/// The beat of the staff that `at` just misses, over or under it: a press a
/// hair off the lines isn't one on the paper.
fn off_the_staff(geometry: &Geometry, at: Point) -> Option<&str> {
    geometry
        .of_kind("beat")
        .filter(|slot| (slot.rect.x..slot.rect.x + slot.rect.w).contains(&at.x))
        .map(|slot| (slot, (slot.rect.y - at.y).max(at.y - slot.rect.y - slot.rect.h)))
        .filter(|(slot, off)| *off <= slot.rect.h * OFF_THE_STAFF)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(slot, _)| slot.id.as_ref())
}

/// The first beat slot of bar `bar` that `from` keeps, else its last, else
/// the bar.
fn slot_at(geometry: &Geometry, bar: u32, from: impl Fn(&tool::Anchor) -> bool) -> Option<Rect> {
    let parent = format!("bar:{bar}");
    let mut slots: Vec<&tool::Anchor> = geometry
        .of_kind("beat")
        .filter(|a| a.parent.as_deref() == Some(parent.as_str()))
        .collect();
    slots.sort_by(|a, b| a.num("tick").total_cmp(&b.num("tick")));
    slots
        .iter()
        .find(|a| from(a))
        .or(slots.last())
        .map(|a| a.rect)
        .or_else(|| geometry.get(&parent).map(|a| a.rect))
}

#[cfg(test)]
mod tests;
