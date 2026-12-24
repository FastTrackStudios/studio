//! Normal mode's rhythm keys on chord symbols: `/` turns the bars selected
//! into their rhythm and back, and a duration or the dot on a beat strikes
//! the chord there for that long.

use chart::{ChartAction, ChartViewAction};
use keyflow_lang::edit::{Duration, Pos, Value, rhythm};

use crate::gesture::Selected;
use crate::modes;
use crate::tools::{Context, start_of};

/// `action` on the chords selected in Normal mode. None when it isn't one of
/// these, or there's no chord for it.
pub fn run(context: &mut Context, action: ChartViewAction) -> Option<Option<ChartAction>> {
    if context.input.mode().is_input() || context.editing.typing.is_some() {
        return None;
    }
    match action {
        ChartViewAction::ToggleSpelling => toggle(context),
        ChartViewAction::ChartDigit { digit } => strike(context, Some(Value::from_key(digit)?)),
        ChartViewAction::ToggleDot => strike(context, None),
        _ => None,
    }
}

/// The bars covered by what's selected, from 0.
fn covered(context: &Context) -> Vec<usize> {
    if context.has_notes() {
        return context.input.state.picks.iter().map(|pick| pick.bar).collect();
    }
    context
        .editing
        .selected
        .bars()
        .into_iter()
        .filter_map(|bar| (bar as usize).checked_sub(1))
        .collect()
}

/// The bars selected from slashes into their rhythm, or back, as one edit.
fn toggle(context: &mut Context) -> Option<Option<ChartAction>> {
    let model = context.model.clone()?;
    let bars = covered(context);
    if bars.is_empty() {
        return None;
    }
    let out = rhythm::toggle(&model.text, &model.chart, &model.score, &bars);
    context.said = out.said;
    Some(out.text.map(|text| ChartAction::SetChartText { text }))
}

/// The chord on the beat selected struck there for `value`, or dotted. None
/// where notes are (the note keys' own), where no chord sounds, and for a
/// digit in a chart in numbers, which types a degree.
fn strike(context: &mut Context, value: Option<Value>) -> Option<Option<ChartAction>> {
    let model = context.model.clone()?;
    let degree = value.is_some() && model.score.numbers.is_some();
    if degree || context.has_notes() || !matches!(context.editing.selected, Selected::Beat { .. }) {
        return None;
    }
    let (bar, tick) = start_of(context.editing.selected, &context.page)?;
    let at = Pos {
        bar: (bar as usize).checked_sub(1)?,
        tick,
    };
    if model.score.bars.get(at.bar)?.written || !rhythm::has_chord(&model.score, at) {
        return None;
    }
    let step = modes::edit(&model, &context.input, |_, score| match value {
        Some(value) => rhythm::strike(score, at, Duration::new(value)),
        None => rhythm::dot(score, at),
    });
    Some(context.take(step))
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::gesture::Editing;
    use crate::modes::Model;
    use crate::tools;

    /// A chart of `line` with `selected`.
    fn context(line: &str, selected: Selected) -> Context {
        let text = format!("Song\n#C 120bpm 4/4\n\nVS\n{line}\n");
        let editing = Editing { selected, typing: None };
        Context {
            model: Some(Rc::new(Model::read(&text).expect("reads"))),
            editing,
            ..Context::default()
        }
    }

    fn written(context: &mut Context, action: ChartViewAction) -> String {
        let Some(ChartAction::SetChartText { text }) = tools::run(context, action) else {
            panic!("nothing written: {:?}", context.said)
        };
        text
    }

    #[test]
    fn a_slash_turns_every_bar_selected_into_its_rhythm_in_one_edit() {
        let mut context = context("| G // D // | C // F // |", Selected::Bars { from: 1, to: 2 });
        let text = written(&mut context, ChartViewAction::ToggleSpelling);
        assert!(text.contains("G_2 D_2") && text.contains("C_2 F_2"), "{text}");
    }

    #[test]
    fn a_duration_on_a_beat_of_slashes_is_a_kick_there() {
        let mut context = context("| G //// |", Selected::Beat { bar: 1, beat: 4 });
        let text = written(&mut context, ChartViewAction::ChartDigit { digit: 5 });
        assert!(text.contains("G_2. G_4"), "{text}");
        assert_eq!(context.editing.selected, Selected::Beat { bar: 1, beat: 4 });
    }
}
