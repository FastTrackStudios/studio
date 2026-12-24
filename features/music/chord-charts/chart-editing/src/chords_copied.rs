//! Bars' chord symbols copied without their melodies, and written over
//! other bars' chords, the melodies there left as they are.

use chart::ChartRefusal;
use keyflow_lang::edit::commit::{splice_syntax, written_bars};
use keyflow_lang::edit::{ChordBar, Score, Slot};
use keyflow_lang::text::chart::read_chart;

use crate::page::drawn_bars;

/// The chords of bars copied, a bar each; None for one that says none (a
/// bar of melody the chord before sounds on through).
#[derive(Debug, Clone, PartialEq)]
pub struct Chords(Vec<Option<ChordBar>>);

impl Chords {
    /// How many bars they are over.
    pub fn bars(&self) -> u32 {
        u32::try_from(self.0.len()).unwrap_or(u32::MAX)
    }
}

/// The chords of bars `from` to `to` (page numbers, from 1) of the chart
/// `text`.
///
/// # Errors
///
/// [`ChartRefusal`]: the text doesn't read, a bar isn't there, none of them
/// has a chord, or one's chords can't be written alone.
pub fn chords_in(text: &str, from: u32, to: u32) -> Result<Chords, ChartRefusal> {
    let chart = read_chart(text).map_err(ChartRefusal::does_not_read)?;
    let bars = drawn_bars(&chart);
    let chords = (from..=to)
        .map(|bar| {
            let measure = bars.get(bar.wrapping_sub(1) as usize).ok_or(ChartRefusal::NoSuchBar { bar })?;
            let cannot = |why| ChartRefusal::CannotEdit { bar, why };
            let mut line = ChordBar::from_measure(measure);
            if line.events.iter().all(|event| event.slot == Slot::Hold) && line.locked.is_none() {
                return Ok(None);
            }
            if let Some(why) = line.locked.take() {
                return Err(cannot(why));
            }
            // A `%` is the chords it repeats: it goes where another bar is before it.
            line.simile = false;
            line.to_text().map_err(cannot)?;
            Ok(Some(line))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if chords.iter().all(Option::is_none) {
        return Err(ChartRefusal::CannotEdit {
            bar: from,
            why: "there are no chords in it to copy".to_owned(),
        });
    }
    Ok(Chords(chords))
}

/// `text` with `chords` in the place of its chords from bar `bar` on, every
/// melody as it was. Those past the last bar are bars added after it.
///
/// # Errors
///
/// [`ChartRefusal`]: the text doesn't read, bar `bar` isn't there, or a bar
/// is in another meter than its chords or can't take them.
pub fn chords_over(text: &str, bar: u32, Chords(chords): &Chords) -> Result<String, ChartRefusal> {
    let chart = read_chart(text).map_err(ChartRefusal::does_not_read)?;
    let bars = drawn_bars(&chart).len();
    let first = (bar as usize)
        .checked_sub(1)
        .filter(|first| *first < bars)
        .ok_or(ChartRefusal::NoSuchBar { bar })?;
    let (over, past) = chords.split_at(chords.len().min(bars - first));
    let mut score = Score::from_text(text, &chart);
    let mut changed = Vec::new();
    for (index, chords) in (first..).zip(over) {
        let (Some(new), Some(line)) = (chords, score.chords.get_mut(index)) else {
            continue;
        };
        if new.length != line.length {
            return Err(ChartRefusal::CannotEdit {
                bar: u32::try_from(index + 1).unwrap_or(bar),
                why: "the chords copied are of a bar in another meter".to_owned(),
            });
        }
        line.clone_from(new);
        changed.push(index);
    }
    let cannot = |why| ChartRefusal::CannotEdit { bar, why };
    let (written, chart) = if changed.is_empty() {
        (text.to_owned(), chart)
    } else {
        let (written, chart) = written_bars(text, &chart, &score, &changed).map_err(cannot)?;
        (written, std::sync::Arc::new(chart))
    };
    if past.is_empty() {
        return Ok(written);
    }
    let meter = drawn_bars(&chart).last().map_or((4, 4), |last| last.time_signature);
    let cells = past
        .iter()
        .map(|chords| chords.as_ref().map_or_else(|| ChordBar::empty(meter).to_text(), ChordBar::to_text))
        .collect::<Result<Vec<_>, _>>()
        .map_err(cannot)?;
    splice_syntax(&written, &chart, bars, &cells.join(" | "))
        .map(|(text, _)| text)
        .map_err(cannot)
}
