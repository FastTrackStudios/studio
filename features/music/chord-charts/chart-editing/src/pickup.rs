//! The pickup a chart opens with: `!T1/4 pickup G_4`, a bar as long as its
//! own meter that isn't counted, on a line of its own before bar 1.

use chart::ChartRefusal;
use chord_chart::Chart;
use keyflow_lang::edit::{ChordBar, ChordEvent, Duration, Slot, TICKS_PER_WHOLE};
use keyflow_lang::text::chart::read_chart;

use crate::bars::{add, remove_bar};
use crate::marks::{PICKUP, block_opens, leading, melody_beats, span};
use crate::page::drawn_bars;

/// `text` opening with a pickup `length` long, the one there made so, or
/// with none (a length of 0).
///
/// A pickup ends where bar 1 starts: made longer it gets a rest before its
/// music, and made shorter it loses only rests.
pub(crate) fn set_pickup(text: &str, chart: &Chart, length: (u8, u8)) -> Result<String, ChartRefusal> {
    let bars = drawn_bars(chart);
    let first = *bars.first().ok_or(ChartRefusal::NoChart)?;
    let refused = |why: String| ChartRefusal::CannotEdit { bar: 1, why };
    let there = first.pickup.is_some();
    if length.0 == 0 {
        return if there {
            remove_bar(text, chart, 1)
        } else {
            Err(ChartRefusal::NoPickup)
        };
    }
    let full = match first.drawn_meter() {
        (0, _) => (4, 4),
        meter => meter,
    };
    let long = ticks(length);
    if long >= ticks(full) {
        return Err(refused(format!("a pickup is shorter than a bar of {}/{}", full.0, full.1)));
    }
    let made = if there {
        let (start, end) = span(text, chart, 1)?;
        let bar = &text[start..end];
        let bar = if block_opens(bar) == 0 {
            let words = leading(bar).last().map_or(0, |((_, to), _)| *to);
            format!("{} {}", &bar[..words], chords(ChordBar::from_measure(first), length)?)
        } else if let Some(more) = long.checked_sub(ticks(first.time_signature)) {
            bar.replace("m{", &format!("m{{ {}", rests(more)))
        } else if melody_beats(first) * f64::from(TICKS_PER_WHOLE) / 4.0 > f64::from(long) + 0.001 {
            return Err(refused("its notes are longer than that: shorten them first".to_owned()));
        } else {
            bar.to_owned()
        };
        format!("{}{}{}", &text[..start], in_meter(&bar, length), &text[end..])
    } else {
        let bar = in_meter(&format!("{PICKUP} {}", rests(long).trim_end()), length);
        add(text, chart, 0, Some(&bar))?
    };
    let after = read_chart(&made).map_err(ChartRefusal::does_not_read)?;
    let after = drawn_bars(&after);
    let kept = after.len() == bars.len() + usize::from(!there);
    if !kept || after.first().is_none_or(|bar| bar.pickup.is_none() || bar.time_signature != length) {
        return Err(refused("written there, it would change how the bars are counted".to_owned()));
    }
    Ok(made)
}

fn ticks((over, under): (u8, u8)) -> u32 {
    u32::from(over) * TICKS_PER_WHOLE / u32::from(under.max(1))
}

/// `bar`'s own meter made `length`, before the word that makes it a pickup.
fn in_meter(bar: &str, length: (u8, u8)) -> String {
    let written = format!("!T{}/{} {PICKUP}", length.0, length.1);
    let at = bar.find(PICKUP).unwrap_or(0);
    let before = bar[..at].trim_end();
    let from = match before.rfind(char::is_whitespace).map_or(0, |space| space + 1) {
        from if before[from..].starts_with("!T") => from,
        _ => at,
    };
    format!("{}{written}{}", &bar[..from], &bar[at + PICKUP.len()..])
}

/// Rests that last `ticks`, each with the space after it.
fn rests(mut ticks: u32) -> String {
    let mut out = String::new();
    for under in [1, 2, 4, 8, 16, 32] {
        let long = TICKS_PER_WHOLE / under;
        while ticks >= long {
            out.push_str(&format!("r{under} "));
            ticks -= long;
        }
    }
    out
}

/// The chords of `line` in a bar `length` long, ending where it ends.
fn chords(mut line: ChordBar, length: (u8, u8)) -> Result<String, ChartRefusal> {
    let refused = |why: String| ChartRefusal::CannotEdit { bar: 1, why };
    if let Some(why) = line.locked {
        return Err(refused(why));
    }
    let silent = line
        .events
        .iter()
        .take_while(|event| matches!(event.slot, Slot::Rest | Slot::Space))
        .count();
    let own = line.events.split_off(silent);
    let sounds: u32 = own.iter().map(|event| event.duration.ticks()).sum();
    let Some(silence) = ticks(length).checked_sub(sounds) else {
        return Err(refused("its chords are longer than that: shorten them first".to_owned()));
    };
    let rests = Duration::split(silence).into_iter().map(|duration| ChordEvent {
        slot: Slot::Rest,
        duration,
    });
    line.events = rests.chain(own).collect();
    line.length = ticks(length);
    line.beat = TICKS_PER_WHOLE / u32::from(length.1.max(1));
    line.written.clear();
    line.simile = false;
    line.to_text().map_err(refused)
}
