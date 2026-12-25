//! The input modes on the engraved page: keyflow-lang's note input
//! (`keyflow_lang::edit::input`: by note name, by duration, via syntax)
//! driven by keys and presses, each edit written back as the chart's
//! action.
//!
//! Where the input is lives in the document's units (a bar and a tick),
//! never in pixels, so the same modes work wherever the music is drawn:
//! here, or a MIDI item engraved in the arrangement (#1139).
//!
//! An edit is written through the chart's text for now: the changed bars
//! written into the `.kf` (`commit::written_bars`, the syntax typed spliced
//! in by `commit::splice_syntax`) and sent as `chart.set_chart_text`. The
//! notation document (#943, #944) replaces that with actions on the
//! notated MIDI, which an arrangement item needs too.

use chart::{ChartAction, HeaderField};
use chord_chart::Chart;
use keyflow_lang::edit::commit::{splice_syntax, written_bars};
use keyflow_lang::edit::{InputState, Mode, Op, Pos, Put, Score, Target};

use chart::ChartViewAction;

use crate::keys::{Held, action_for, by_degree, is_typing, op_for};

/// The chart as note input reads it: its text, parsed, and its bars.
#[derive(Clone)]
pub struct Model {
    pub text: String,
    pub chart: std::sync::Arc<chord_chart::Chart>,
    pub score: Score,
}

impl PartialEq for Model {
    fn eq(&self, other: &Self) -> bool {
        // What it is read from: the same text is the same model.
        self.text == other.text
    }
}

impl Model {
    /// `text` read for note input.
    ///
    /// # Errors
    ///
    /// The text doesn't read as a chart.
    pub fn read(text: &str) -> Result<Model, String> {
        let chart = keyflow_lang::text::chart::read_document(text)?;
        let score = Score::from_text(text, &chart);
        Ok(Model {
            text: text.to_owned(),
            chart,
            score,
        })
    }
}

/// The input modes' view state: the note input state, and in the syntax
/// mode what is being typed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Input {
    pub state: InputState,
    pub typed: String,
}

impl Input {
    pub fn mode(&self) -> Mode {
        self.state.mode
    }
}

/// What a key or press did in the input modes.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub input: Input,
    /// The edit it makes.
    pub action: Option<ChartAction>,
    /// What it couldn't do, or something the person should be told.
    pub said: Option<String>,
}

/// `key` in the input modes as a view with no keymap reads it: typed in
/// the syntax mode, else its action ([`action_for`], [`run`]). None when
/// it isn't theirs.
pub fn key(model: &Model, input: &Input, key: &str, held: Held) -> Option<Step> {
    if is_typing(held)
        && let Some(step) = typed(model, input, key)
    {
        return Some(step);
    }
    run(model, input, action_for(key, held)?)
}

/// `action` in the input modes, or None when it isn't theirs (Normal
/// mode's own: the selection's).
pub fn run(model: &Model, input: &Input, action: ChartViewAction) -> Option<Step> {
    // Y: notes instead of chord symbols, or back (the status line says so).
    if action == ChartViewAction::SwitchNoteTarget {
        if !input.mode().is_input() {
            return None;
        }
        let other = match input.state.target {
            Target::Chords => Target::Notes,
            Target::Notes => Target::Chords,
        };
        return Some(apply(model, input, Op::Target(other)));
    }
    if action == ChartViewAction::ToggleSpelling {
        return input
            .mode()
            .is_input()
            .then(|| edit(model, input, |state, score| state.toggle_spelling(score)));
    }
    if let ChartViewAction::ToggleChordMark { articulation } = action {
        if !input.mode().is_input() {
            return None;
        }
        // A command after the chord (a fermata, a stop) is the page's.
        let sign = articulation.sign()?.to_string();
        return Some(edit(model, input, |state, score| state.toggle_mark(score, &sign)));
    }
    // N from duration mode is the letters, not out of note input.
    if action == ChartViewAction::NoteInputByName && input.state.by_degree.is_some() {
        return Some(apply(model, input, Op::Mode(Mode::NoteName)));
    }
    let action = input.state.by_degree.map_or(action, |kind| by_degree(action, kind));
    let op = op_for(action, input.mode())?;
    Some(apply(model, input, op))
}

/// In note input, the selected chord symbol retyped as `typed` (`C` as
/// `C/D`), its length kept.
pub fn retype(model: &Model, input: &Input, typed: &str) -> Step {
    edit(model, input, |state, score| state.set_chord(score, typed))
}

/// The selected chord symbol, as written: what retyping it starts from.
#[must_use]
pub fn selected_symbol(model: &Model, input: &Input) -> Option<String> {
    input.state.selected_symbol(&model.score)
}

/// `key` typed in the syntax mode ([`crate::keys::is_typing`]), or None
/// in any other mode.
pub fn typed(model: &Model, input: &Input, key: &str) -> Option<Step> {
    (input.mode() == Mode::Syntax).then(|| syntax_key(model, input, key))
}

/// A press on the bar and tick (keyflow's) at `at`, in a note
/// input mode: the cursor goes there. None in Normal mode.
pub fn press(model: &Model, input: &Input, at: Pos) -> Option<Step> {
    input.mode().is_input().then(|| apply(model, input, Op::MoveTo(at)))
}

/// A click on the staff in note input: the note on staff step `step` put at
/// `at`, or taken away ([`InputState::put`]).
pub fn put(model: &Model, input: &Input, at: Pos, step: i32, how: Put) -> Step {
    edit(model, input, |state, score| state.put(score, at, step, how))
}

/// `op` applied: the state moved, and the bars it changed written into the
/// text as one action.
///
/// Text typed is written before another mode takes its place; what doesn't
/// read stays, with why. (Escape typed drops it: [`syntax_key`].)
pub fn apply(model: &Model, input: &Input, op: Op) -> Step {
    let leaves = matches!(op, Op::Mode(_) | Op::ByDegree(_) | Op::Escape);
    if leaves && input.mode() == Mode::Syntax && !input.typed.trim().is_empty() {
        return typed_then(model, input, op);
    }
    edit(model, input, |state, score| state.apply(score, op))
}

/// What is typed written, then `op`: one change to the chart.
fn typed_then(model: &Model, input: &Input, op: Op) -> Step {
    let wrote = syntax_key(model, input, "Enter");
    let Some(ChartAction::SetChartText { text }) = &wrote.action else {
        return wrote;
    };
    let Ok(now) = Model::read(text) else { return wrote };
    let mut from = wrote.input.clone();
    from.state.cursor.bar = from.state.cursor.bar.min(now.score.bars.len().saturating_sub(1));
    let then = edit(&now, &from, |state, score| state.apply(score, op));
    Step {
        input: then.input,
        action: then.action.or(wrote.action),
        said: then.said,
    }
}

/// The input's state changed by `change`, and the bars it changed written
/// into the text as one action.
///
/// One that runs off the end of the chart gets the bars it needs added
/// there, as MuseScore adds them, in the same edit.
pub(crate) fn edit(
    model: &Model,
    input: &Input,
    change: impl Fn(&mut keyflow_lang::edit::InputState, &mut keyflow_lang::edit::Score) -> keyflow_lang::edit::Outcome,
) -> Step {
    let bars = model.score.bars.len();
    let mut longer: Option<Model> = None;
    let (state, score, outcome) = loop {
        let model = longer.as_ref().unwrap_or(model);
        let mut state = input.state.clone();
        let mut score = model.score.clone();
        let outcome = change(&mut state, &mut score);
        if outcome.short
            && score.bars.len() < bars + MOST_ADDED
            && let Some(more) = a_bar_longer(model)
        {
            longer = Some(more);
            continue;
        }
        break (state, score, outcome);
    };
    let model = longer.as_ref().unwrap_or(model);
    let typed = if state.mode == Mode::Syntax {
        input.typed.clone()
    } else {
        String::new()
    };
    // Entered in part (cut at the last barline): written, and why told.
    let said = outcome.refused.or(outcome.note);
    if outcome.changed.is_empty() {
        return Step {
            input: Input { state, typed },
            action: None,
            said,
        };
    }
    match written_bars(&model.text, &model.chart, &score, &outcome.changed).map(|(text, chart)| in_its_clef(&model.chart, &chart, text)) {
        Ok(text) => Step {
            input: Input { state, typed },
            action: Some(ChartAction::SetChartText { text }),
            said,
        },
        // Nothing written: the state stays where it was.
        Err(why) => Step {
            input: input.clone(),
            action: None,
            said: Some(why),
        },
    }
}

/// `text` (reading as `now`) in the clef the page showed as it was written
/// on: a chart that names none is in the one its notes ask for, and naming
/// it keeps a few high notes entered in the bass from turning the page to
/// the treble under the hand.
fn in_its_clef(was: &Chart, now: &Chart, text: String) -> String {
    let clef = was.clef();
    if now.clef() == clef {
        return text;
    }
    let named = ChartAction::SetHeader {
        field: HeaderField::Clef,
        value: clef.word().to_owned(),
    };
    chart_editing::edit_text(&text, &named).unwrap_or(text)
}

/// The most bars an entry adds at the end: a whole note in the shortest
/// meters.
const MOST_ADDED: usize = 8;

/// `model`'s chart with an empty bar after its last, when one can be added.
fn a_bar_longer(model: &Model) -> Option<Model> {
    let (text, _) = splice_syntax(&model.text, &model.chart, model.score.bars.len(), "r1").ok()?;
    Model::read(&text).ok()
}

/// A key in the syntax mode: typed text gathers at the cursor; Enter
/// writes it over the bars from the cursor's (`C /// | Am7 // F //`) and
/// moves past them; Escape leaves the mode.
fn syntax_key(model: &Model, input: &Input, key: &str) -> Step {
    let mut next = input.clone();
    let mut action = None;
    let mut said = None;
    match key {
        "Escape" => {
            let _ = next.state.apply(&mut model.score.clone(), Op::Escape);
            next.typed.clear();
        }
        "Backspace" => {
            next.typed.pop();
        }
        "Enter" => match splice_syntax(&model.text, &model.chart, next.state.cursor.bar, &next.typed) {
            Ok((text, bars)) => {
                action = Some(ChartAction::SetChartText { text });
                next.state.cursor = Pos {
                    bar: next.state.cursor.bar + bars,
                    tick: 0,
                };
                next.typed.clear();
            }
            Err(why) => said = Some(why),
        },
        one if one.chars().count() == 1 => next.typed.push_str(one),
        _ => {}
    }
    Step { input: next, action, said }
}

/// The input's place as the published geometry names it: the bar (from
/// 1) and the tick (the engraver's 1920 a whole).
pub fn place(at: Pos) -> (u32, i32) {
    (at.bar as u32 + 1, i32::try_from(at.tick / PER_ENGRAVED).unwrap_or(0))
}

/// Keyflow's ticks in one of the engraver's.
const PER_ENGRAVED: u32 = keyflow_lang::edit::TICKS_PER_WHOLE / 1920;

/// A bar (from 1) and a tick (the engraver's) as the input's place: where
/// what `score` has there starts, which in a septuplet is between two of
/// the engraver's.
pub fn pos(score: &Score, bar: u32, tick: i32) -> Pos {
    let (bar, from) = (bar.saturating_sub(1) as usize, tick.max(0).unsigned_abs() * PER_ENGRAVED);
    let starts = (0..4)
        .filter_map(|voice| score.voice_bars(voice).get(bar))
        .flat_map(|line| line.starts());
    let tick = starts
        .filter(|start| (from..from + PER_ENGRAVED).contains(start))
        .min()
        .unwrap_or(from);
    Pos { bar, tick }
}

/// What the status line says in an input mode: the mode, what the next
/// key enters and where (keyflow-lang's own line), and in the syntax mode
/// what is typed.
pub fn status(model: &Model, input: &Input) -> String {
    let line = input.state.status(&model.score);
    match input.mode() {
        Mode::Syntax => format!("{line} · typed: {}▏ (Enter writes it from here)", input.typed),
        _ => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHART: &str = "S\n120bpm 4/4\n\nVS 4\nG\nD\nEm\nC\n";

    fn model(text: &str) -> Model {
        Model::read(text).expect("reads")
    }

    fn written(step: &Step) -> String {
        match &step.action {
            Some(ChartAction::SetChartText { text }) => text.clone(),
            other => panic!("no text written: {other:?} ({:?})", step.said),
        }
    }

    fn keys(model: &Model, input: Input, keys: &[(&str, Held)]) -> (Input, Vec<Step>) {
        let mut input = input;
        let mut steps = Vec::new();
        for (k, held) in keys {
            let step = key(model, &input, k, *held).unwrap_or_else(|| panic!("{k} is an input key"));
            input = step.input.clone();
            steps.push(step);
        }
        (input, steps)
    }

    const NONE: Held = Held {
        shift: false,
        ctrl: false,
        alt: false,
    };

    /// Chords with no section named over them take notes, and one that
    /// runs over the last barline adds the bar it needs.
    #[test]
    fn text_typed_is_written_as_another_mode_takes_over_and_kept_with_why_when_it_does_not_read() {
        let model = model(CHART);
        let typing = |typed: &str| {
            let mut input = apply(&model, &Input::default(), Op::Mode(Mode::Syntax)).input;
            typed.clone_into(&mut input.typed);
            input
        };
        for op in [Op::Mode(Mode::NoteName), Op::ByDegree(keyflow_lang::edit::Kind::Notes), Op::Escape] {
            let step = apply(&model, &typing("C /// | Am7 // F //"), op.clone());
            assert!(written(&step).contains("Am7"), "{op:?}: {}", written(&step));
            assert_ne!(step.input.mode(), Mode::Syntax, "{op:?}");
            assert!(step.input.typed.is_empty());
        }
        let step = apply(&model, &typing("C / / / / / /"), Op::Mode(Mode::NoteName));
        assert!(step.action.is_none() && step.said.is_some(), "{:?}", step.said);
        assert_eq!((step.input.mode(), step.input.typed.as_str()), (Mode::Syntax, "C / / / / / /"));
    }

    #[test]
    fn notes_go_on_a_chart_with_no_sections_and_past_its_end() {
        let model = model("S\nC F\n\nBb C/E\n");
        assert_eq!(model.score.bars.len(), 4);
        let mut start = Input::default();
        start.state.mode = Mode::NoteName;
        start.state.target = Target::Notes;
        start.state.cursor = Pos { bar: 3, tick: 0 };
        start.state.duration = keyflow_lang::edit::music::Duration::new(keyflow_lang::edit::music::Value::Whole);
        let (_, first) = keys(&model, start.clone(), &[("d", NONE)]);
        let one = Model::read(&written(&first[0])).expect("reads");
        assert_eq!(one.score.bars.len(), 4, "{}", one.text);
        start.state.cursor = Pos { bar: 3, tick: 80_640 };
        let (_, past) = keys(&one, start, &[("e", NONE)]);
        let more = Model::read(&written(&past[0])).expect("reads");
        let lengths: Vec<_> = more.score.bars.iter().map(|bar| bar.length).collect();
        assert_eq!(lengths.len(), 5, "{lengths:?} {}", more.text);
        assert!(more.text.contains("\nC F\n\n"), "{}", more.text);
    }

    #[test]
    fn by_note_name_a_letter_enters_at_the_duration_and_moves_on() {
        let model = model(CHART);
        let (input, steps) = keys(&model, Input::default(), &[("n", NONE), ("6", NONE), ("a", NONE)]);
        assert_eq!(input.mode(), Mode::NoteName);
        let text = written(steps.last().unwrap());
        let after = Model::read(&text).expect("what's written reads");
        assert!(text.contains("<< G ; m{ A:22 r2 } >>"), "an A under the bar's G: {text}");
        assert_eq!(after.score.bars.len(), model.score.bars.len());
        assert_eq!(input.state.cursor.bar, 0);
        assert_eq!(input.state.cursor.tick, 80_640, "on by a half");
    }

    #[test]
    fn a_key_that_moves_writes_nothing() {
        let model = model(CHART);
        let (input, steps) = keys(
            &model,
            Input::default(),
            &[("n", NONE), ("ArrowRight", Held { ctrl: true, ..NONE })],
        );
        assert!(steps.iter().all(|s| s.action.is_none()));
        assert_eq!(input.state.cursor.bar, 1);
    }

    #[test]
    fn via_syntax_what_is_typed_is_written_over_the_bars_from_the_cursor() {
        let model = model(CHART);
        let start = Input {
            state: InputState {
                cursor: Pos { bar: 1, tick: 0 },
                ..InputState::default()
            },
            typed: String::new(),
        };
        let (input, steps) = keys(&model, start, &[("t", Held { ctrl: true, ..NONE })]);
        assert_eq!(input.mode(), Mode::Syntax);
        assert!(steps[0].action.is_none());
        let typing: Vec<(&str, Held)> = "Am7 // F // | Bb"
            .chars()
            .map(|c| {
                (
                    if c == ' ' {
                        " "
                    } else {
                        Box::leak(c.to_string().into_boxed_str()) as &str
                    },
                    NONE,
                )
            })
            .collect();
        let (input, _) = keys(&model, input, &typing);
        assert_eq!(input.typed, "Am7 // F // | Bb");
        let entered = key(&model, &input, "Enter", NONE).expect("syntax");
        let text = written(&entered);
        assert!(text.contains("Am7 // F //") && text.contains("Bb"), "{text}");
        assert_eq!(entered.input.state.cursor.bar, 3, "past the two bars written");
        assert!(entered.input.typed.is_empty());
        Model::read(&text).expect("what's written reads");
    }

    #[test]
    fn syntax_that_does_not_fit_or_read_is_refused_and_nothing_written() {
        let model = model(CHART);
        // Five quarters in a bar of four.
        let input = Input {
            state: InputState {
                mode: Mode::Syntax,
                cursor: Pos { bar: 1, tick: 0 },
                ..InputState::default()
            },
            typed: "C_4 C_4 C_4 C_4 C_4".into(),
        };
        let refused = key(&model, &input, "Enter", NONE).expect("syntax");
        assert_eq!(refused.action, None, "{:?}", refused.action);
        assert!(refused.said.is_some(), "says why");
        assert_eq!(refused.input.typed, "C_4 C_4 C_4 C_4 C_4", "what was typed kept");
        let nothing = Input {
            typed: String::new(),
            ..input
        };
        assert_eq!(key(&model, &nothing, "Enter", NONE).expect("syntax").action, None, "nothing typed");
    }

    #[test]
    fn escape_leaves_any_mode_and_normal_keys_are_not_input_keys() {
        let model = model(CHART);
        let syntax = Input {
            state: InputState {
                mode: Mode::Syntax,
                ..InputState::default()
            },
            typed: "Am".into(),
        };
        assert_eq!(key(&model, &syntax, "Escape", NONE).unwrap().input.mode(), Mode::Normal);
        let noting = Input {
            state: InputState {
                mode: Mode::NoteName,
                ..InputState::default()
            },
            typed: String::new(),
        };
        assert_eq!(key(&model, &noting, "Escape", NONE).unwrap().input.mode(), Mode::Normal);
        assert_eq!(key(&model, &Input::default(), "c", NONE), None, "Normal's own");
    }

    #[test]
    fn y_switches_note_input_between_chord_symbols_and_notes() {
        let model = model(CHART);
        let noting = Input {
            state: InputState {
                mode: Mode::NoteName,
                ..InputState::default()
            },
            typed: String::new(),
        };
        let notes = key(&model, &noting, "y", NONE).expect("an input key");
        assert_eq!(notes.input.state.target, Target::Notes);
        assert_eq!(
            key(&model, &notes.input, "y", NONE).expect("an input key").input.state.target,
            Target::Chords
        );
        assert_eq!(key(&model, &Input::default(), "y", NONE), None, "Normal mode's");
    }

    #[test]
    fn a_press_in_note_input_moves_the_cursor_there() {
        let model = model(CHART);
        let noting = Input {
            state: InputState {
                mode: Mode::NoteName,
                ..InputState::default()
            },
            typed: String::new(),
        };
        // Bar 3 is one chord the whole bar: the cursor goes to it.
        let step = press(&model, &noting, pos(&model.score, 3, 960)).expect("note input");
        assert_eq!(step.input.state.cursor, Pos { bar: 2, tick: 0 });
        assert_eq!(place(Pos { bar: 2, tick: 80_640 }), (3, 960));
        assert_eq!(pos(&model.score, 3, 960), Pos { bar: 2, tick: 80_640 });
        assert_eq!(
            press(&model, &Input::default(), pos(&model.score, 3, 0)),
            None,
            "Normal mode's press selects"
        );
    }
}
