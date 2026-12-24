//! The rhythm of the melody notes selected: made slashes and back (`/`),
//! regrouped by the beat, or held to the next note (Alt+W).

use chart::{ChartAction, ChartViewAction};
use keyflow_lang::edit::notes::{self, Change, Pick};
use keyflow_lang::edit::{Pos, Score, slashes};

use crate::gesture::Selected;
use crate::tools::{Context, start_of};

/// `action` on the notes selected in Normal mode. None when it isn't one of
/// these, or what's selected has no melody (chords' bars are
/// [`crate::rhythm`]'s).
pub fn run(context: &mut Context, action: ChartViewAction) -> Option<Option<ChartAction>> {
    let change = match action {
        ChartViewAction::ToggleSpelling => Change::Slashes,
        ChartViewAction::RegroupRhythms => Change::Regroup,
        ChartViewAction::ExtendToNextNote => Change::Extend,
        _ => return None,
    };
    if context.input.mode().is_input() || context.editing.typing.is_some() {
        return None;
    }
    let model = context.model.clone()?;
    let mut picks = selected(context, &model.score);
    picks.retain(|pick| slashes::of_melody(&model.score, *pick));
    if picks.is_empty() {
        return None;
    }
    context.input.state.picks = picks;
    Some(context.change(change))
}

/// What's selected, the slashes in it too, which a press or a bar leaves out
/// of the notes picked.
fn selected(context: &Context, score: &Score) -> Vec<Pick> {
    let bars = match context.editing.selected {
        Selected::Bar(bar) => Some((bar, bar)),
        Selected::Bars { from, to } => Some((from, to)),
        _ => None,
    };
    if let Some((from, to)) = bars {
        return in_bars(score, from as usize, to as usize).unwrap_or_default();
    }
    if !context.input.state.picks.is_empty() || !matches!(context.editing.selected, Selected::Beat { .. }) {
        return context.input.state.picks.clone();
    }
    let slash = start_of(context.editing.selected, &context.page).and_then(|(bar, tick)| {
        let bar = (bar as usize).checked_sub(1)?;
        slashes::slash_at(score, Pos { bar, tick })
    });
    slash.into_iter().collect()
}

/// Everything in the bars `from` to `to`, counted from 1: the first voice
/// too where no line is written.
fn in_bars(score: &Score, from: usize, to: usize) -> Option<Vec<Pick>> {
    let first = |bar: usize| Pick {
        bar,
        tick: 0,
        voice: 0,
        head: None,
    };
    let (from, to) = (from.checked_sub(1)?, to.checked_sub(1)?);
    let tick = *score.voice_bars(0).get(to)?.starts().last()?;
    Some(notes::between(score, first(from), Pick { tick, ..first(to) }))
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::gesture::Editing;
    use crate::modes::Model;
    use crate::tools;

    /// `action` done to the first bar of `line`: the bar as it is then.
    fn after(line: &str, action: ChartViewAction) -> String {
        let text = format!("Song\n#C 120bpm 4/4\n\nVS\n{line}\n");
        let mut context = Context {
            model: Some(Rc::new(Model::read(&text).expect("reads"))),
            editing: Editing {
                selected: Selected::Bar(1),
                typing: None,
            },
            ..Context::default()
        };
        let Some(ChartAction::SetChartText { text }) = tools::run(&mut context, action) else {
            panic!("nothing written: {:?}", context.said)
        };
        text.lines().last().unwrap_or_default().to_owned()
    }

    #[test]
    fn a_melody_bar_s_notes_go_to_slashes_and_back_and_chords_keep_theirs() {
        let slashed = after("<< C ; m{ E:44 F:44 G:42 } >>", ChartViewAction::ToggleSpelling);
        assert!(slashed.contains("m{ /4 /4 /2 }"), "{slashed}");
        let back = after(&slashed, ChartViewAction::ToggleSpelling);
        assert!(back.contains("m{ B:44 B:44 B:42 }"), "{back}");
        assert!(after("G // D //", ChartViewAction::ToggleSpelling).contains("G_2 D_2"));
    }

    #[test]
    fn a_bar_is_regrouped_and_its_notes_held() {
        let grouped = after("<< C ; m{ E:44 F:42 G:44 } >>", ChartViewAction::RegroupRhythms);
        assert!(grouped.contains("m{ E:44 F:44~ F:44 G:44 }"), "{grouped}");
        let held = after("<< C ; m{ E:44 r4 G:42 } >>", ChartViewAction::ExtendToNextNote);
        assert!(held.contains("m{ E:42 G:42 }"), "{held}");
    }
}
