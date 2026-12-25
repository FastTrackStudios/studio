//! More selected from what is: every note like the one selected, in the
//! chart or in the bars selected, and all of a chord one note is selected of.

use chart::ChartViewAction;
use keyflow_lang::edit::notes::{self, Pick};
use keyflow_lang::edit::{Duration, Event, EventKind, Score};

use crate::tools::Context;

/// What a note or rest has to be to be like the one selected.
enum Like {
    /// A rest this long.
    Rest(Duration),
    /// A note of this pitch, alone or in a chord.
    Note(i32),
    /// A chord of these pitches, lowest first.
    Chord(Vec<i32>),
}

/// The pitches of `event`, lowest first.
fn pitches(event: &Event) -> Vec<i32> {
    let mut pitches: Vec<i32> = event.notes().iter().map(|note| note.midi()).collect();
    pitches.sort_unstable();
    pitches
}

impl Like {
    /// What is like `pick`: a slash is like nothing.
    fn of(score: &Score, pick: Pick) -> Option<Like> {
        let event = notes::event_of(score, pick)?;
        let notes = event.notes();
        match (event.kind, pick.head.and_then(|head| notes.get(usize::from(head)))) {
            (EventKind::Rest, _) => Some(Like::Rest(event.duration)),
            (EventKind::Slash, _) => None,
            (_, Some(note)) => Some(Like::Note(note.midi())),
            _ if notes.len() > 1 => Some(Like::Chord(pitches(&event))),
            _ => event.pitch().map(|note| Like::Note(note.midi())),
        }
    }

    /// What of `event`, at `pick`, is like it.
    fn within(&self, pick: Pick, event: &Event) -> Vec<Pick> {
        let whole = |is: bool| if is { vec![pick] } else { Vec::new() };
        match self {
            Like::Rest(duration) => whole(event.kind == EventKind::Rest && event.duration == *duration),
            Like::Chord(chord) => whole(pitches(event) == *chord),
            Like::Note(midi) => (0u8..)
                .zip(event.notes())
                .filter(|(_, note)| note.midi() == *midi)
                .map(|(head, _)| Pick { head: Some(head), ..pick })
                .collect(),
        }
    }
}

/// Every note and rest of the melodies in the bars `from` to `to` that is
/// like one of `picks`.
#[must_use]
pub fn similar(score: &Score, picks: &[Pick], from: usize, to: usize) -> Vec<Pick> {
    let likes: Vec<Like> = picks.iter().filter_map(|pick| Like::of(score, *pick)).collect();
    let mut found = Vec::new();
    for pick in notes::in_bars(score, from, to) {
        // A bar with no melody written shows the chords' slashes, not a rest.
        let written = score.voice_bars(pick.voice).get(pick.bar).is_some_and(|bar| bar.written);
        if let Some(event) = notes::event_of(score, pick).filter(|_| written) {
            found.extend(likes.iter().flat_map(|like| like.within(pick, &event)));
        }
    }
    notes::settle(score, &mut found);
    found
}

/// `picks` with each note of a chord made the whole chord.
#[must_use]
pub fn whole_chords(score: &Score, picks: &[Pick]) -> Vec<Pick> {
    let mut whole: Vec<Pick> = picks.iter().map(|pick| Pick { head: None, ..*pick }).collect();
    notes::settle(score, &mut whole);
    whole
}

/// `action`, when it is one of these, done in Normal mode. None when it
/// isn't.
pub fn run(context: &mut Context, action: ChartViewAction) -> Option<()> {
    use ChartViewAction as A;
    let ours = matches!(action, A::SelectSimilarNotes | A::SelectSimilarInRange | A::SelectWholeChord);
    if !ours || context.input.mode().is_input() || context.editing.typing.is_some() {
        return None;
    }
    let model = context.model.clone()?;
    let (score, picks) = (&model.score, &context.input.state.picks);
    let (Some(first), Some(last)) = (picks.first(), picks.last()) else {
        context.said = Some("Select a note first".into());
        return Some(());
    };
    let found = match action {
        A::SelectWholeChord => whole_chords(score, picks),
        A::SelectSimilarNotes => similar(score, picks, 0, score.bars.len().saturating_sub(1)),
        // The note pressed first, and the bars Shift+click reached from it.
        _ => {
            let pressed = context
                .input
                .state
                .pivot
                .filter(|pivot| picks.iter().any(|pick| pick.covers(*pivot)));
            similar(score, &[pressed.unwrap_or(*first)], first.bar, last.bar)
        }
    };
    context.said = None;
    if !found.is_empty() {
        context.choose(found);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use keyflow_lang::edit::TICKS_PER_WHOLE;

    use super::*;
    use crate::modes::Model;

    /// Three bars, `picks` selected in them, the first pressed first.
    fn selected(picks: &[Pick]) -> Context {
        let text = "Song\n120bpm 4/4 #C\n\nvs 3\n\
                    | << C ; m{ C:44 E:44 r2 } >> | << C ; m{ <C:4 E:4 G:4>4 r4 r2 } >> | << C ; m{ E:44 r4 C:42 } >> |\n";
        let mut context = Context {
            model: Some(Rc::new(Model::read(text).expect("the chart reads"))),
            ..Context::default()
        };
        context.input.state.pivot = picks.first().copied();
        context.choose(picks.to_vec());
        context
    }

    /// The note on `beat` of `bar`, both from 0.
    fn on(bar: usize, beat: u32, head: Option<u8>) -> Pick {
        Pick {
            bar,
            tick: beat * TICKS_PER_WHOLE / 4,
            voice: 0,
            head,
        }
    }

    /// What's selected after `action` with `picks` selected.
    fn after(picks: &[Pick], action: ChartViewAction) -> Vec<Pick> {
        let mut context = selected(picks);
        assert_eq!(run(&mut context, action), Some(()));
        context.input.state.picks
    }

    #[test]
    fn every_note_or_rest_like_the_one_selected_is_selected() {
        use ChartViewAction as A;
        let e = [on(0, 1, None), on(1, 0, Some(1)), on(2, 0, None)];
        assert_eq!(after(&[on(0, 1, None)], A::SelectSimilarNotes), e);
        assert_eq!(after(&[on(1, 0, Some(1))], A::SelectSimilarNotes), e);
        assert_eq!(
            after(&[on(0, 2, None)], A::SelectSimilarNotes),
            [on(0, 2, None), on(1, 2, None)],
            "the half rests"
        );
        // Pressed, and Shift+click to the second bar.
        let range = [on(0, 1, None), on(0, 2, None), on(1, 0, None)];
        assert_eq!(after(&range, A::SelectSimilarInRange), e[..2]);
    }

    #[test]
    fn a_note_of_a_chord_becomes_all_of_it() {
        let chord = after(&[on(1, 0, Some(2)), on(1, 0, Some(0))], ChartViewAction::SelectWholeChord);
        assert_eq!(chord, [on(1, 0, None)]);
    }
}
