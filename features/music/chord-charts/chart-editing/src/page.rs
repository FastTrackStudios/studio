//! The page a chart's text draws: its sections and bars, each bar's chord
//! line (keyflow's own reading of it: `ChordBar`), its key, meter and
//! tempo changes, the words sung in it, and when it plays on the song.

use chart::{ChartPage, PageBar, PageSection, Push, Slot, SlotKind, TICKS_PER_WHOLE};
use chord_chart::Chart;
use keyflow_lang::edit::{ChordBar, Slot as Line, bars, chords};
use keyflow_lang::text::bar_times::{BarClock, bar_times};
use keyflow_lang::text::chart::read_chart;
use tempo_map::{BarPosition, TempoMap};

/// The page `text` draws, its bars timed on `tempo` (the song's), bar 1 the
/// bar after the count-in. `title` names it when the chart doesn't.
///
/// # Errors
///
/// The text doesn't read, as the parser says.
pub fn page_of(text: &str, tempo: &TempoMap, title: &str) -> Result<ChartPage, String> {
    let chart = read_chart(text)?;
    let count_in = count_in(&chart);
    let names = section_names(title, text);
    let mut page = ChartPage {
        title: chart
            .metadata
            .title
            .clone()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| title.to_owned()),
        key: chart.initial_key.as_ref().map(chord_chart::Key::short_name),
        tempo: opening_tempo(&chart),
        meter: opening_meter(&chart),
        count_in,
        sections: Vec::new(),
    };
    let played = played(&chart, tempo, count_in);
    let mut number = 0u32;
    let mut meter_before: Option<(u8, u8)> = None;
    for (s, section) in chart.sections.iter().enumerate() {
        if !drawn(section) {
            continue;
        }
        let mut lanes = section.tracks.iter().filter_map(|track| track.lyrics.as_ref()).map(words_by_bar);
        let words = lanes.next().unwrap_or_default();
        let verses: Vec<_> = (2..).zip(lanes).collect();
        let name = names
            .get(page.sections.len())
            .cloned()
            .unwrap_or_else(|| format!("{:?}", section.section.section_type));
        let mut out = PageSection { name, bars: Vec::new() };
        for (i, measure) in section.measures().iter().enumerate() {
            number += 1;
            let meter = if measure.time_signature.0 == 0 {
                (4, 4)
            } else {
                measure.time_signature
            };
            // A pickup's bar is short, its meter the next one's.
            let shown = measure.pickup.unwrap_or(meter);
            let line = ChordBar::from_measure(measure);
            out.bars.push(PageBar {
                number,
                meter,
                slots: slots(&line, measure),
                key: key_change(&chart, s, i),
                meter_change: meter_before.is_some_and(|before| before != shown),
                tempo: tempo_change(&chart, s, i),
                lyric: words.get(&i).cloned(),
                verses: verses.iter().filter_map(|(n, words)| Some((*n, words.get(&i)?.clone()))).collect(),
                sung: sung(section, i, meter),
                plays: played
                    .iter()
                    .filter(|(bar, _)| *bar + 1 == number as usize)
                    .map(|(_, at)| *at)
                    .collect(),
                locked: line.locked.clone().or_else(|| measure.read_only.clone()),
                pickup: measure.pickup.is_some(),
            });
            meter_before = Some(shown);
        }
        page.sections.push(out);
    }
    Ok(page)
}

/// The tempo (none written: none) and meter `text` opens in: what a chart
/// alone is timed by.
///
/// # Errors
///
/// The text doesn't read, as the parser says.
pub fn opening_of(text: &str) -> Result<(Option<f64>, (u8, u8)), String> {
    let chart = read_chart(text)?;
    Ok((opening_tempo(&chart), opening_meter(&chart)))
}

fn opening_meter(chart: &Chart) -> (u8, u8) {
    chart
        .initial_time_signature
        .or(chart.time_signature)
        .map_or((4, 4), |ts| (ts.numerator as u8, ts.denominator as u8))
}

/// Whether a section's bars are drawn (not a count-in, not the end).
pub(crate) fn drawn(section: &chord_chart::ChartSection) -> bool {
    !section.section.section_type.is_compact() && section.section.section_type != chord_chart::sections::SectionType::End
}

/// The bars counted in before bar 1.
fn count_in(chart: &Chart) -> u32 {
    chart
        .sections
        .first()
        .filter(|first| first.section.section_type.is_compact())
        .map_or(0, |count| {
            let bars = count.section.measure_count.unwrap_or_else(|| count.measures().len());
            u32::try_from(bars).unwrap_or(u32::MAX)
        })
}

/// The tempo the chart opens at (`chart.tempo` is the one in force at its
/// end; the first change says what it moved from).
fn opening_tempo(chart: &Chart) -> Option<f64> {
    match chart.tempo_changes.first() {
        Some(first) => first.from_tempo.as_ref(),
        None => chart.tempo.as_ref(),
    }
    .map(|tempo| tempo.bpm)
    .filter(|bpm| *bpm > 0.0)
}

/// The sections' names as the song numbers them (`Verse 1`, `Verse 2`).
fn section_names(title: &str, text: &str) -> Vec<String> {
    chart_reader::written(title, text)
        .map(|read| read.summary.sections.into_iter().map(|section| section.name).collect())
        .unwrap_or_default()
}

/// Each drawn bar's plays, `(drawn index, (start, end))`, on the song's
/// tempo map: bar 1 the song's bar after the count-in.
fn played(chart: &Chart, tempo: &TempoMap, count_in: u32) -> Vec<(usize, (f64, f64))> {
    let own = bar_times(chart, BarClock::at(0.0));
    let start = |n: usize| {
        let bar = i32::try_from(n + count_in as usize + 1).unwrap_or(i32::MAX);
        tempo
            .seconds_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0
    };
    let starts: Vec<f64> = (0..=own.len()).map(start).collect();
    bar_times(
        chart,
        BarClock {
            downbeat: starts[0],
            measured: Some(&starts),
        },
    )
    .into_iter()
    .map(|bar| (bar.bar, (bar.start, bar.end)))
    .collect()
}

/// A bar's chord line as the page draws it: each chord named as the chart
/// reads it (`full_symbol`), a pushed one marked.
fn slots(line: &ChordBar, measure: &chord_chart::Measure) -> Vec<Slot> {
    let mut names = chords::written(measure).iter().map(|chord| chord.full_symbol.clone());
    let mut at = 0;
    line.events
        .iter()
        .map(|event| {
            let length = event.duration.ticks();
            let kind = match &event.slot {
                Line::Chord(token) => {
                    let pushed = Push::read(chords::push_of(token), chords::pull_of(token));
                    let symbol = names
                        .next()
                        .unwrap_or_else(|| token.trim_start_matches(['\'', '>', '.', '!', '^']).to_owned());
                    SlotKind::Chord { symbol, pushed }
                }
                // A space is no chord too; only its drawing differs.
                Line::Rest | Line::Space => SlotKind::Rest,
                Line::Hold => SlotKind::Hold,
            };
            let slot = Slot { at, length, kind };
            at += length;
            slot
        })
        .collect()
}

/// The key written on bar `index` of section `section`, past the opening.
fn key_change(chart: &Chart, section: usize, index: usize) -> Option<String> {
    chart
        .key_changes
        .iter()
        .find(|change| {
            change.section_index == section && usize::try_from(change.position.total_duration.measure.max(0)).unwrap_or(0) == index
        })
        .filter(|change| change.from_key.is_some() || section > 1 || index > 0)
        .map(|change| change.to_key.short_name())
}

/// The tempo a change on bar `index` of section `section` goes to.
fn tempo_change(chart: &Chart, section: usize, index: usize) -> Option<f64> {
    chart
        .tempo_changes
        .iter()
        .find(|change| {
            change.section_index == section && usize::try_from(change.position.total_duration.measure.max(0)).unwrap_or(0) == index
        })
        .map(|change| change.to_tempo.bpm)
}

/// The syllables sung in bar `index` of `section`, every verse's. None when
/// some of its words have no places: which verse is which couldn't be told.
fn sung(section: &chord_chart::chart::types::ChartSection, index: usize, meter: (u8, u8)) -> Vec<chart::Sung> {
    let lanes: Vec<_> = section.tracks.iter().filter_map(|track| track.lyrics.as_ref()).collect();
    if lanes.iter().any(|lane| !lane.timed) {
        return Vec::new();
    }
    let beat = f64::from(TICKS_PER_WHOLE / u32::from(meter.1.max(1)));
    let here = (1..).zip(lanes).flat_map(|(verse, lane)| {
        lane.syllables
            .iter()
            .filter(|syllable| syllable.measure_index == index)
            .map(move |syllable| (verse, syllable))
    });
    here.map(|(verse, syllable)| chart::Sung {
        verse,
        at: settled(f64::from(syllable.beat) * beat),
        word: format!("{}{}", syllable.text, if syllable.hyphen_after { "-" } else { "" }),
    })
    .collect()
}

/// `ticks` of a beat a lane wrote with three decimals, as the note there
/// has them: a triplet's 1.333 is a third.
fn settled(ticks: f64) -> u32 {
    // A sixteenth triplet of a triplet, a quintuplet's and a septuplet's.
    let near = [840.0, 2016.0, 1440.0].map(|unit| (ticks / unit).round() * unit);
    let found = near.into_iter().find(|at| (at - ticks).abs() <= 45.0);
    found.unwrap_or(ticks).round() as u32
}

/// The words sung in each bar of a section (by its index in the section):
/// its lyric lane's syllables, a hyphenated one joined to the next.
pub(crate) fn words_by_bar(line: &chord_chart::chart::LyricLine) -> std::collections::BTreeMap<usize, String> {
    let mut out: std::collections::BTreeMap<usize, String> = std::collections::BTreeMap::new();
    for syllable in &line.syllables {
        if syllable.text == "_" || syllable.text.is_empty() {
            continue;
        }
        let words = out.entry(syllable.measure_index).or_default();
        // `Si- lent` in one bar reads `Si-lent`; a word after a whole one
        // gets a space.
        if !words.is_empty() && !words.ends_with('-') {
            words.push(' ');
        }
        words.push_str(&syllable.text);
        if syllable.hyphen_after {
            words.push('-');
        }
    }
    out
}

/// The drawn bars of `chart`, as note input numbers them.
pub(crate) fn drawn_bars(chart: &Chart) -> Vec<&chord_chart::Measure> {
    bars(chart)
}
