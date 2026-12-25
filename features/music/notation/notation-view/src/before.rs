//! Where the page was at each text the chart had: its note input and its
//! selection, brought back with the text by undo and redo, as MuseScore's
//! are (`UndoableTransaction::undo`).
//!
//! Undo is the document's own: the page is only given another text. One
//! that's the text before the last edit is that edit undone, and one that's
//! the text after the next is it done again.

use std::hash::{DefaultHasher, Hash, Hasher};

use keyflow_lang::edit::notes::Pick;
use keyflow_lang::edit::{InputState, Pos, notes};

use crate::gesture::{Entry, Selected, Typing};
use crate::marked::Marked;
use crate::syllables::Spot;
use crate::tools::Context;

/// How many edits are remembered.
const MOST: usize = 100;

/// A text by its length and hash: a long chart costs little to remember.
type Key = (usize, u64);

fn key(text: &str) -> Key {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    (text.len(), hasher.finish())
}

/// Where the page is: the note input's state and what's selected.
#[derive(Debug, Clone, Default)]
struct Place {
    state: InputState,
    selected: Selected,
}

impl Place {
    fn of(context: &Context) -> Place {
        Place {
            state: context.input.state.clone(),
            selected: context.editing.selected,
        }
    }
}

/// A change of the text: what it was and is, and the page's place at each.
struct Change {
    before: (Key, Place),
    after: (Key, Place),
    /// Made on this page, not elsewhere (typed in the text, someone else's).
    ours: bool,
}

/// The changes of the chart shown, those undone kept to be done again.
#[derive(Default)]
pub struct Before {
    song: String,
    text: String,
    key: Key,
    /// The page's edits counted so far.
    edits: u64,
    /// The place an edit was made at, until its text is shown.
    from: Option<Place>,
    /// The place when last shown.
    here: Place,
    changes: Vec<Change>,
    /// How many of them are done: the rest are undone.
    done: usize,
}

impl Before {
    /// `text` of `song` shown, after `edits` edits made on the page. Another
    /// text that came by undo or redo puts `context` back where it was at
    /// it; any other is remembered. `context` has the text's model already.
    pub fn shown(&mut self, context: &mut Context, song: &str, text: &str, edits: u64) {
        if self.edits != edits {
            self.edits = edits;
            self.from = Some(self.here.clone());
        }
        if self.song != song {
            *self = Before {
                song: song.to_owned(),
                text: text.to_owned(),
                key: key(text),
                edits,
                ..Before::default()
            };
        } else if self.text != text {
            self.changed(context, text);
        }
        self.here = Place::of(context);
    }

    fn changed(&mut self, context: &mut Context, text: &str) {
        let now = key(text);
        text.clone_into(&mut self.text);
        let was = std::mem::replace(&mut self.key, now);
        context.follow(text);
        match self.from.take() {
            Some(from) => self.remember((was, from), (now, Place::of(context)), true),
            None => match self.back_to(now) {
                Some(place) => context.put_back(&place, text),
                None => self.remember((was, self.here.clone()), (now, Place::of(context)), false),
            },
        }
    }

    /// The place at the text `now`, when undoing or doing again leads to it:
    /// the nearest, for typing undone is many changes at once.
    fn back_to(&mut self, now: Key) -> Option<Place> {
        let (done, undone) = self.changes.split_at(self.done);
        let undo = done.iter().rev().position(|change| change.before.0 == now);
        let redo = undone.iter().position(|change| change.after.0 == now);
        match (undo, redo) {
            (Some(back), on) if on.is_none_or(|on| back <= on) => {
                self.done -= back + 1;
                Some(self.changes[self.done].before.1.clone())
            }
            (_, Some(on)) => {
                self.done += on + 1;
                Some(self.changes[self.done - 1].after.1.clone())
            }
            _ => None,
        }
    }

    /// A change made: what was undone is gone. Those made elsewhere one
    /// after another in one place (a text typed) are one.
    fn remember(&mut self, before: (Key, Place), after: (Key, Place), ours: bool) {
        self.changes.truncate(self.done);
        match self.changes.last_mut() {
            Some(last) if !ours && !last.ours && last.after.1.selected == before.1.selected => last.after = after,
            _ => self.changes.push(Change { before, after, ours }),
        }
        if self.changes.len() > MOST {
            self.changes.remove(0);
        }
        self.done = self.changes.len();
    }
}

impl Context {
    /// The bars are at other numbers, by an edit made elsewhere: everything
    /// held by a bar's number goes with its bar. What was being typed on one
    /// that was taken out goes with it, and is said.
    pub fn renumber(&mut self, now: &crate::Renumbered<'_>) {
        let pos = |at: Pos| {
            let bar = (now.bar)(u32::try_from(at.bar).ok()? + 1)?;
            Some(Pos {
                bar: usize::try_from(bar).ok()?.checked_sub(1)?,
                ..at
            })
        };
        let pick = |at: Pick| pos(at.pos()).map(|to| Pick { bar: to.bar, ..at });
        let spot = |at: Spot| (now.bar)(at.bar).map(|bar| Spot { bar, ..at });
        let selected = match self.editing.selected {
            Selected::Nothing => Some(Selected::Nothing),
            Selected::Bar(bar) => (now.bar)(bar).map(Selected::Bar),
            Selected::Beat { bar, beat } => (now.bar)(bar).map(|bar| Selected::Beat { bar, beat }),
            Selected::Bars { from, to } => {
                let there = || (from.min(to)..=from.max(to)).filter_map(|bar| (now.bar)(bar));
                there().min().zip(there().max()).map(|(from, to)| Selected::Bars { from, to })
            }
            Selected::Section(section) => (now.section)(section).map(Selected::Section),
        };
        let state = &mut self.input.state;
        let cursor = pos(state.cursor);
        let typing = self.editing.typing.take();
        let was_typing = typing.is_some();
        self.editing.typing = typing.and_then(|typing| {
            let entry = match typing.entry {
                Entry::Syllable(at) => Entry::Syllable(spot(at)?),
                Entry::Retype => cursor.map(|_| Entry::Retype)?,
                entry => selected.map(|_| entry)?,
            };
            Some(Typing { entry, ..typing })
        });
        if was_typing && self.editing.typing.is_none() {
            self.said = Some("Someone else took out the bar you were typing in".to_owned());
        }
        self.editing.selected = selected.unwrap_or_default();
        // Its bar gone, the cursor is at the start of the one before it, or the first.
        state.cursor = cursor.unwrap_or_else(|| {
            let before = (0..state.cursor.bar).rev().find_map(|bar| pos(Pos { bar, tick: 0 }));
            before.unwrap_or_default()
        });
        state.selected = state.selected.and_then(pos);
        state.pivot = state.pivot.and_then(pick);
        state.picks = std::mem::take(&mut state.picks).into_iter().filter_map(pick).collect();
        self.bar_pivot = self.bar_pivot.and_then(|bar| (now.bar)(bar));
        self.word = self.word.and_then(spot);
        self.marked = self.marked.take().and_then(|marked| {
            Some(Marked {
                bar: (now.bar)(marked.bar)?,
                ..marked
            })
        });
        self.hovered = Selected::Nothing;
        self.renumbered = self.renumbered.wrapping_add(1);
    }

    /// Back at `place`, where the page was at `text`. The mode stays the one
    /// it's in now, and something being typed is left alone.
    fn put_back(&mut self, place: &Place, text: &str) {
        if self.editing.typing.is_some() {
            return;
        }
        let mode = self.input.mode();
        let state = &mut self.input.state;
        match (place.state.mode.is_input(), mode.is_input()) {
            (true, true) => {
                let by_degree = state.by_degree;
                *state = InputState {
                    mode,
                    by_degree,
                    target: by_degree.map_or(place.state.target, |kind| kind.target()),
                    ..place.state.clone()
                };
                self.editing.selected = place.selected;
            }
            (false, false) => {
                state.picks.clone_from(&place.state.picks);
                state.pivot = place.state.pivot;
                self.editing.selected = place.selected;
            }
            // Out of note input since: what was entered last is selected.
            (true, false) => {
                state.selected = place.state.selected;
                state.voice = place.state.voice;
                self.editing.selected = place.selected;
                self.leave_input();
            }
            // Into it since: it goes on from the notes that were selected.
            (false, true) => {
                if let Some(pick) = place.state.picks.first() {
                    state.cursor = pick.pos();
                    state.selected = Some(pick.pos());
                    state.voice = pick.voice;
                    self.editing.selected = place.selected;
                }
            }
        }
        self.said = None;
        self.settle(text);
    }

    /// `text` is the chart now, whoever wrote it: what's selected is what it
    /// has there. A bar selected (the one that moved up where one was taken
    /// out, the empty one put in) has its own notes picked, not those of the
    /// bar that had its number.
    fn follow(&mut self, text: &str) {
        if self.input.mode().is_input() || self.model.as_ref().is_none_or(|model| model.text != text) {
            return;
        }
        // The last bar taken out: the last there is now.
        let last = crate::gesture::numbers(&self.page).last().copied().unwrap_or(u32::MAX);
        match &mut self.editing.selected {
            Selected::Bar(bar) => *bar = last.min(*bar),
            Selected::Bars { from, to } => (*from, *to) = (last.min(*from), last.min(*to)),
            Selected::Beat { bar, .. } if *bar > last => self.editing.selected = Selected::Bar(last),
            _ => {}
        }
        match self.editing.selected {
            // With a mark selected, no notes are.
            Selected::Bar(_) | Selected::Bars { .. } if self.marked().is_none() => self.pick_bars(),
            _ => self.settle(text),
        }
    }

    /// The notes selected held to those `text` has.
    fn settle(&mut self, text: &str) {
        let Some(model) = self.model.clone().filter(|model| model.text == text) else {
            return;
        };
        let state = &mut self.input.state;
        notes::settle(&model.score, &mut state.picks);
        state.pivot = state.pivot.and_then(|pivot| notes::settled(&model.score, pivot));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use keyflow_lang::edit::{Mode, Pos, Target};
    use tool::Out;

    use super::*;
    use crate::keys::Held;
    use crate::modes::Model;
    use crate::tools::{ChartTool, Shared};

    const NONE: Held = Held {
        shift: false,
        ctrl: false,
        alt: false,
    };

    /// The chart tool over a chart, shown again after every key.
    struct Page {
        tool: ChartTool,
        context: Shared,
        before: Before,
        edits: u64,
    }

    impl Page {
        /// A chart of one bar whose melody is `bar`.
        fn new(bar: &str) -> Page {
            let context: Shared = Rc::new(RefCell::new(Context::default()));
            let mut page = Page {
                tool: ChartTool::new(context.clone()),
                context,
                before: Before::default(),
                edits: 0,
            };
            page.show(&format!("Song\n120bpm 4/4 #C\n\nvs 1\n| << C ; m{{ {bar} }} >> |\n"));
            page
        }

        /// The page given `text`: by undo or redo, unless an edit was counted.
        fn show(&mut self, text: &str) {
            let mut context = self.context.borrow_mut();
            context.model = Some(Rc::new(Model::read(text).expect("the chart reads")));
            self.before.shown(&mut context, "Song", text, self.edits);
        }

        fn text(&self) -> String {
            self.context.borrow().model.as_ref().expect("a model").text.clone()
        }

        /// `name` pressed, and the edit it makes shown.
        fn key(&mut self, name: &str) {
            let mut text = self.text();
            if let Out::Commit(actions) = self.tool.key(name, NONE) {
                self.edits += 1;
                for action in actions {
                    let chart::ChartAction::SetChartText { text: written } = action else {
                        panic!("an edit of the text: {action:?}")
                    };
                    text = written;
                }
            }
            self.show(&text);
        }

        /// Entering notes by name from the chart's start.
        fn entering(bar: &str) -> Page {
            let mut page = Page::new(bar);
            {
                let state = &mut page.context.borrow_mut().input.state;
                state.mode = Mode::NoteName;
                state.target = Target::Notes;
            }
            page.show(&page.text());
            page
        }

        fn state(&self) -> InputState {
            self.context.borrow().input.state.clone()
        }

        fn first_note(&self) -> String {
            let context = self.context.borrow();
            let model = context.model.as_ref().expect("a model");
            model.score.bars[0].events[0]
                .notes()
                .first()
                .map(|note| note.name())
                .unwrap_or_default()
        }
    }

    #[test]
    fn an_entry_undone_puts_the_cursor_back_where_it_was_and_redone_after_it() {
        let mut page = Page::entering("r1");
        let (empty, at_start) = (page.text(), page.state());
        page.key("c");
        let (entered, past_it) = (page.text(), page.state());
        assert_ne!(past_it.cursor, Pos::default());
        page.show(&empty);
        assert_eq!(page.state(), at_start, "undone");
        page.show(&entered);
        assert_eq!(page.state(), past_it, "done again");
        // The wrong note taken back, the right one goes in its place.
        page.show(&empty);
        page.key("d");
        assert!(page.first_note().starts_with('D'), "{}", page.text());
        assert_eq!(page.state().cursor, past_it.cursor);
    }

    #[test]
    fn several_entries_are_undone_one_by_one() {
        let mut page = Page::entering("r1");
        let mut was = vec![(page.text(), page.state())];
        for name in ["c", "d", "e"] {
            page.key(name);
            was.push((page.text(), page.state()));
        }
        for (text, state) in was[..3].iter().rev().chain(&was[1..]) {
            page.show(text);
            assert_eq!(page.state(), *state, "{text}");
        }
    }

    #[test]
    fn duration_mode_is_undone_key_by_key_and_stays_what_it_is_now() {
        let mut page = Page::new("r1");
        let on = |kind| chart::ChartViewAction::NoteInputByDegree { enters: kind };
        crate::tools::run(&mut page.context.borrow_mut(), on(chart::Enters::Notes));
        page.show(&page.text());
        let mut was = vec![(page.text(), page.state())];
        // Three degrees, up a step, sharp, down an octave, twice as long.
        for name in ["1", "2", "3", "ArrowUp", "+", "w"] {
            page.key(name);
            assert_ne!(was.last().expect("one").0, page.text(), "{name} is an edit");
            was.push((page.text(), page.state()));
        }
        assert!(page.text().contains("F#"), "{}", page.text());
        for (text, state) in was[..was.len() - 1].iter().rev() {
            page.show(text);
            assert_eq!(page.state(), *state, "{text}");
        }
        for (text, state) in &was[1..] {
            page.show(text);
            assert_eq!(page.state(), *state, "{text}");
        }
        // Switched since: undo leaves the switch where it is.
        crate::tools::run(&mut page.context.borrow_mut(), on(chart::Enters::Rhythms));
        page.show(&was[2].0);
        assert_eq!(page.state().by_degree, Some(keyflow_lang::edit::Kind::Rhythms));
        assert_eq!(page.state().cursor, was[2].1.cursor);
    }

    #[test]
    fn several_notes_deleted_are_all_selected_again_when_undone() {
        let mut page = Page::new("C:44 D:44 E:44 F:44");
        let text = page.text();
        let picks = {
            let mut context = page.context.borrow_mut();
            let picks = notes::in_bars(&context.model.as_ref().expect("a model").score, 0, 0);
            context.choose(picks.clone());
            picks
        };
        assert_eq!(picks.len(), 4);
        page.show(&text);
        page.key("Delete");
        assert_ne!(page.text(), text);
        page.show(&text);
        assert_eq!(page.state().picks, picks);
        assert!(page.context.borrow().has_notes());
    }

    #[test]
    fn undone_in_another_mode_the_mode_stays() {
        let mut page = Page::entering("r1");
        let empty = page.text();
        page.key("c");
        let entered = page.text();
        page.key("Escape");
        page.show(&empty);
        assert_eq!(page.state().mode, Mode::Normal);
        assert!(page.state().picks.is_empty(), "the note is gone");
        page.show(&entered);
        assert_eq!(page.state().mode, Mode::Normal);
        assert_eq!(page.state().picks.len(), 1, "the note entered");
    }

    #[test]
    fn an_edit_back_to_an_earlier_text_is_no_undo() {
        let mut page = Page::entering("r1");
        let empty = page.text();
        page.key("c");
        let past_it = page.state();
        page.edits += 1;
        page.show(&empty);
        assert_eq!(page.state(), past_it);
    }

    #[test]
    fn so_many_are_kept_and_none_for_another_chart() {
        let mut before = Before::default();
        let mut context = Context::default();
        for edit in 0..(MOST as u64 + 50) {
            before.shown(&mut context, "Song", &format!("{edit}"), edit);
        }
        assert_eq!((before.changes.len(), before.done), (MOST, MOST));
        before.shown(&mut context, "Another", "0", 0);
        assert!(before.changes.is_empty());
    }

    #[test]
    fn a_bar_selected_has_its_own_notes_picked_once_the_one_before_it_is_gone() {
        let shown = |context: &mut Context, before: &mut Before, text: &str, edits: u64| {
            context.page = chart_editing::page_of(text, &tempo_map::TempoMap::default(), "").expect("a page");
            context.model = Some(Rc::new(Model::read(text).expect("the chart reads")));
            before.shown(context, "song", text, edits);
        };
        let text = |bars: &str| format!("T\n#C 100bpm 4/4\n\nVS {}\n{bars}\n", bars.split(" | ").count());
        let (mut context, mut before) = (Context::default(), Before::default());
        shown(&mut context, &mut before, &text("m{ C:42 D:42 } | m{ C:44 D:44 E:42 }"), 0);
        context.editing.selected = Selected::Bar(1);
        context.pick_bars();
        shown(&mut context, &mut before, &text("m{ C:44 D:44 E:42 }"), 1);
        assert_eq!(context.input.state.picks.len(), 3, "every note of the bar now there");
        // And the last bar taken out: the last there is.
        shown(&mut context, &mut before, &text("m{ C:44 D:44 E:42 } | m{ F:41 }"), 2);
        context.editing.selected = Selected::Bar(2);
        context.pick_bars();
        shown(&mut context, &mut before, &text("m{ C:44 D:44 E:42 }"), 3);
        assert_eq!(context.editing.selected, Selected::Bar(1));
        assert_eq!(context.input.state.picks.len(), 3);
    }
}
