//! What is heard of a press or an edit, by itself: the note entered or moved,
//! the notehead pressed, the chord symbol written or pressed, as MuseScore
//! plays them. The page says what ([`Struck`]); the app that shows it plays it.
//!
//! An edit is written into the chart's text and read back before what it made
//! can be told, so an edit is only noted as it is written ([`Ear::wrote`]) and
//! heard once the page has the chart it made ([`Ear::hear`]). Moving about, a
//! length changed, a mark put on or something taken out makes no sound.

use chart::{ChartAction, SlotKind};
use keyflow_lang::edit::notes::{self, Pick};
use keyflow_lang::edit::{Pos, Score, TICKS_PER_WHOLE, Target};
use tool::{Geometry, Point};

use crate::gesture::Selected;
use crate::modes;
use crate::picks;
use crate::tools::{Context, PRESSABLE};

/// Something to be heard for a moment.
#[derive(Debug, Clone, PartialEq)]
pub enum Struck {
    /// These notes together, as MIDI numbers (60 is middle C).
    Notes(Vec<u8>),
    /// The chord symbol written on bar `bar` (from 1), `quarters` quarter
    /// notes from its barline.
    Chord { bar: u32, quarters: f64 },
}

impl Struck {
    /// The chord symbol on the beat `beat` (from 1) of bar `bar`.
    #[must_use]
    pub fn chord_on(page: &chart::ChartPage, bar: u32, beat: u32) -> Option<Struck> {
        let ticks = page.bar(bar)?.beat_ticks() * beat.saturating_sub(1);
        Some(Struck::Chord {
            bar,
            quarters: f64::from(ticks) * 4.0 / f64::from(chart::TICKS_PER_WHOLE),
        })
    }

    fn chord_at(at: Pos) -> Struck {
        Struck::Chord {
            bar: at.bar as u32 + 1,
            quarters: f64::from(at.tick) * 4.0 / f64::from(TICKS_PER_WHOLE),
        }
    }
}

fn pitches(score: &Score, picks: &[Pick]) -> Vec<u8> {
    let notes = notes::picked_notes(score, picks);
    notes.iter().filter_map(|pitch| u8::try_from(pitch.midi()).ok()).collect()
}

/// What a press at `at` sounds, outside note input: the notehead there, or
/// the chord symbol. In note input a press enters a note, which is an edit.
#[must_use]
pub fn pressed(context: &Context, geometry: &Geometry, at: Point) -> Option<Struck> {
    let model = context.model.as_ref().filter(|_| !context.input.mode().is_input())?;
    if let Some((pick, _)) = picks::at(geometry, &model.score, at) {
        return Some(Struck::Notes(pitches(&model.score, &[pick]))).filter(|_| picks::is_pitched(&model.score, pick));
    }
    let under = geometry.at(at);
    let on = under.iter().find(|anchor| PRESSABLE.contains(&anchor.kind.as_str()))?;
    (on.kind.as_str() == "chord").then(|| Struck::chord_at(modes::pos(&model.score, on.num("bar") as u32, on.num("tick") as i32)))
}

/// What the page is on that has a sound, and where.
#[derive(Debug, Clone, PartialEq)]
struct On {
    at: Pos,
    /// Where note input goes on from: a note entered over the same note
    /// moves only this.
    cursor: Option<Pos>,
    what: What,
}

#[derive(Debug, Clone, PartialEq)]
enum What {
    Notes(Vec<u8>),
    Chord(String),
}

impl On {
    fn of(context: &Context) -> Option<On> {
        let score = &context.model.as_ref()?.score;
        let state = &context.input.state;
        if context.input.mode().is_input() {
            let at = state.selected?;
            let what = match state.target {
                Target::Notes => What::Notes(pitches(score, &[notes::drawn(score, at, state.voice, None)?])),
                Target::Chords => What::Chord(state.selected_symbol(score)?),
            };
            return Some(On {
                at,
                cursor: Some(state.cursor),
                what,
            });
        }
        if context.has_notes() {
            // Of a phrase, its first note or chord.
            let first = *state.picks.first()?;
            let together: Vec<Pick> = state
                .picks
                .iter()
                .copied()
                .filter(|pick| (pick.pos(), pick.voice) == (first.pos(), first.voice))
                .collect();
            return Some(On {
                at: first.pos(),
                cursor: None,
                what: What::Notes(pitches(score, &together)),
            });
        }
        let Selected::Beat { bar, beat } = context.editing.selected else {
            return None;
        };
        let written = context.page.bar(bar)?;
        let tick = written.beat_ticks() * beat.saturating_sub(1);
        let symbol = written.slots.iter().find_map(|slot| match &slot.kind {
            SlotKind::Chord { symbol, .. } if slot.at == tick => Some(symbol.clone()),
            _ => None,
        })?;
        Some(On {
            at: Pos {
                bar: bar.saturating_sub(1) as usize,
                tick,
            },
            cursor: None,
            what: What::Chord(symbol),
        })
    }

    /// What it sounds after an edit made on `was`; none for one that changed
    /// nothing heard, or only took notes out of a chord.
    fn struck(&self, was: Option<&On>) -> Option<Struck> {
        if was == Some(self) {
            return None;
        }
        match &self.what {
            What::Notes(now) if now.is_empty() => None,
            What::Notes(now) => {
                let fewer = was.is_some_and(|was| {
                    was.at == self.at
                        && matches!(&was.what, What::Notes(had) if had.len() > now.len() && now.iter().all(|note| had.contains(note)))
                });
                (!fewer).then(|| Struck::Notes(now.clone()))
            }
            What::Chord(_) => Some(Struck::chord_at(self.at)),
        }
    }
}

/// An edit written, until the page has the chart it made.
#[derive(Debug, Clone, PartialEq)]
enum Wrote {
    /// The whole text: what it made is where the editing is.
    Text(String),
    /// A chord symbol typed on a beat: known already.
    Chord { bar: u32, beat: u32 },
}

/// What the page listens with: kept from one drawing of it to the next.
#[derive(Debug, Default)]
pub(crate) struct Ear {
    text: String,
    on: Option<On>,
    wrote: Option<Wrote>,
}

impl Ear {
    /// `action` was done to the chart.
    pub(crate) fn wrote(&mut self, action: &ChartAction) {
        self.wrote = match action {
            ChartAction::SetChartText { text } => Some(Wrote::Text(text.clone())),
            ChartAction::SetChord { bar, beat, .. } => Some(Wrote::Chord { bar: *bar, beat: *beat }),
            _ => None,
        };
    }

    /// What the last edit made, once `context` has the chart it made: told once.
    pub(crate) fn hear(&mut self, context: &Context) -> Option<Struck> {
        // A text that doesn't read makes nothing to hear.
        let text = &context.model.as_ref()?.text;
        let now = On::of(context);
        let changed = *text != self.text;
        if matches!(&self.wrote, Some(Wrote::Text(written)) if !changed && written != text) {
            return None;
        }
        let was = std::mem::replace(&mut self.on, now);
        if changed {
            self.text.clone_from(text);
        }
        let again = context.entered_again && self.on != was;
        let Some(wrote) = self.wrote.take() else {
            return self.on.as_ref().filter(|_| again)?.struck(None);
        };
        match wrote {
            Wrote::Text(_) => self.on.as_ref()?.struck(was.as_ref()),
            Wrote::Chord { bar, beat } => Struck::chord_on(&context.page, bar, beat),
        }
    }
}

#[cfg(test)]
mod tests;
