//! The chart a song shows, and where it is at a time: what
//! `read.get_chart` (`song_chart::ChartSummary`) and `read.get_chart_at`
//! (`song_chart::ChartPlace`) answer, as old Studio's `SESSION_CHART` and
//! `SESSION_CHART_AT` did at `6985ad98f`.
//!
//! - **Written** ([`written`]): the song's own Keyflow chart
//!   (`song_chart::SongChart`), read by `keyflow-lang`. Its sections as it
//!   writes them, a leading count section its count-in, and its bars as
//!   played (`keyflow_lang::text::bar_times`): a repeat's second pass is
//!   the next bars along, on the chart's own clock from 0, bar 1 after the
//!   count-in (the song a chart is laid over follows it).
//! - **Generated** ([`generated`]): a song nobody has charted shows its
//!   road map: its sections (the regions on the ruler most of them are
//!   on) with their bars from the tempo map, bars before the first section
//!   a count-in, bars between two sections a section of their own, every
//!   bar slashes, a meter change written where the tempo map has one.
//!   Its bars are the tempo map's, so they keep step with the song.
//!
//! - **Derived from the song's MIDI**: the generated chart's bars hold
//!   the chords the song's notes sound ([`Heard`]: its parts, or a chord
//!   track), detected as old Studio's MIDI importer detected them
//!   (`keyflow_lang::midi::import::chords_of`: two or more notes sounding
//!   together, old Studio's port of Lil Chordbox; at `6985ad98f` it served
//!   the MIDI editor's harmony view and charting a MIDI file, not a
//!   session), spelt in the song's key, which its header names. A bar
//!   writes the chords starting in it, in order; one where none starts
//!   writes the chord still sounding; one with none, slashes. It's chords
//!   per bar: where in the bar each starts isn't written (Keyflow shares
//!   a bar evenly).
//!
//! - **Read from the chart's MIDI** ([`from_chart_midi`]): the chart item
//!   (`midi_conventions::Role::Chart`) holds the chart as spelt notes and
//!   notation events (`chart_midi`); its `.kf` text is read back from them,
//!   so a chart written as MIDI (or a chart item whose notes were edited)
//!   shows as the chart it is: the same sections, bars, chords and
//!   spellings, rhythm and cues. [`shown_with`] puts it between a written
//!   chart and one derived from the song's notes.
//!
//! A written chart that doesn't parse, or has no sections, shows the
//! generated one ([`shown`]), as old Studio showed the generated chart for
//! a `.kf` that didn't fit (and refused one with no sections).
//!
//! Old Studio's generated chart also wrote its markers as cues and its
//! tempo changes as tempo marks; those aren't written here.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use chord_chart::chord::{DetectedChord, MidiNote};
use song_key::Key;

use chord_chart::Chart;
use chord_chart::sections::SectionType;
use keyflow_lang::text::bar_times::{BarClock, DEFAULT_BPM, bar_times};
use keyflow_lang::text::chart::read_chart;
use marker::{Marker, Region};
use song_chart::{ChartBar, ChartPlace, ChartSection, ChartSource, ChartSummary, SongChart, place_at};
use tempo_map::{BarPosition, TempoMap, TimeSignature};
use time::Seconds;

/// Two times this close are one place, seconds.
const NEAR: f64 = 1e-6;

/// A chart read: what it shows, and its bars as played, in time order.
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    pub summary: ChartSummary,
    pub bars: Vec<ChartBar>,
}

impl Read {
    /// Where the chart is at `at` seconds.
    pub fn at(&self, at: f64) -> ChartPlace {
        place_at(&self.bars, self.summary.source, at)
    }
}

/// A note the song sounds, on the project's beats (quarter notes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub start: f64,
    pub end: f64,
    pub pitch: u8,
    pub velocity: u8,
}

/// What a chart is made from when nobody has written one: the song's
/// sections, its tempo map, its key and the notes it sounds.
#[derive(Debug, Clone, Copy)]
pub struct Song<'a> {
    pub title: &'a str,
    pub regions: &'a [Region],
    pub tempo: &'a TempoMap,
    pub key: Option<Key>,
    pub notes: &'a [Heard],
}

/// The chart the song shows: its own when it has one that reads, else the
/// one generated from its sections, tempo map, key and notes.
pub fn shown(chart: &SongChart, song: &Song<'_>) -> Read {
    shown_marked(chart, song, &[])
}

/// [`shown`], a generated chart's bars cued by the song's `markers` that
/// are cues (a hit, a cut, a stop: [`cue`]).
pub fn shown_marked(chart: &SongChart, song: &Song<'_>, markers: &[Marker]) -> Read {
    chart
        .text
        .as_deref()
        .and_then(|text| written(song.title, text).ok())
        .filter(|read| !read.summary.sections.is_empty())
        .unwrap_or_else(|| generated_marked(song, markers))
}

/// What a marker says on a chart, when it's a cue for the band: `>` is a
/// hit, anything else as named. None for what isn't one: a drum hit found
/// in the audio (`kick`, `snare 53%`), the song's own bookmarks
/// (`SONGSTART`, `=END`, `COUNT-IN`), or nothing.
pub fn cue(name: &str) -> Option<String> {
    let name = name.trim();
    // A found hit's confidence (`snare 53%`).
    let bare = match name.rsplit_once(' ') {
        Some((word, sure)) if sure.ends_with('%') && sure[..sure.len() - 1].chars().all(|c| c.is_ascii_digit()) => word.trim(),
        _ => name,
    };
    let lower = bare.to_ascii_lowercase();
    const FOUND: [&str; 12] = [
        "kick", "snare", "crash", "tom", "hat", "hihat", "hi-hat", "ride", "clap", "cymbal", "perc", "rim",
    ];
    const BOOKMARKS: [&str; 8] = [
        "songstart",
        "songend",
        "count-in",
        "countin",
        "count in",
        "start",
        "end",
        "end of song",
    ];
    if bare.is_empty() || bare.starts_with('=') || FOUND.contains(&lower.as_str()) || BOOKMARKS.contains(&lower.as_str()) {
        return None;
    }
    let shown: String = if bare == ">" {
        "Hit".to_owned()
    } else {
        bare.chars().filter(|c| !matches!(c, '"' | ';' | '\\')).collect()
    };
    // Capitalised as a cue is (`stop` is "Stop").
    let mut letters = shown.chars();
    let shown: String = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default();
    Some(shown).filter(|shown| !shown.trim().is_empty())
}

/// The cues of `markers` in the bar from `start` to `end` seconds, as one
/// text cue: each name once, with the beats it falls on unless only the
/// first (`Hit 2, 4&`). None when the bar has none.
fn cues_in(markers: &[Marker], tempo: &TempoMap, start: f64, end: f64) -> Option<String> {
    let mut named: Vec<(String, Vec<String>)> = Vec::new();
    let mut here: Vec<&Marker> = markers.iter().filter(|m| m.at >= start - NEAR && m.at < end - NEAR).collect();
    here.sort_by(|a, b| a.at.total_cmp(&b.at));
    for marker in here {
        let Some(name) = cue(&marker.name) else { continue };
        let at = tempo.bar_at(Seconds(marker.at + NEAR));
        let half = at.fraction >= 0.25 && at.fraction < 0.75;
        let beat = format!("{}{}", at.beat + i32::from(at.fraction >= 0.75), if half { "&" } else { "" });
        match named.iter_mut().find(|(n, _)| *n == name) {
            Some((_, beats)) if !beats.contains(&beat) => beats.push(beat),
            Some(_) => {}
            None => named.push((name, vec![beat])),
        }
    }
    let said: Vec<String> = named
        .into_iter()
        .map(|(name, beats)| {
            if beats == ["1"] {
                name
            } else {
                format!("{name} {}", beats.join(", "))
            }
        })
        .collect();
    (!said.is_empty()).then(|| said.join(" · "))
}

/// The chart a chart item's MIDI holds, read back as written: `None` when
/// the item holds no chart notation (an item written before it had any,
/// or ordinary music) or what it holds doesn't read.
pub fn from_chart_midi(title: &str, item: &midi_item::MidiItem) -> Option<Read> {
    let text = chart_midi::read(item).ok()?;
    written(title, &text).ok().filter(|read| !read.summary.sections.is_empty())
}

/// The chart the song shows: its own written chart when it reads, else
/// the chart its chart item's MIDI holds, else the one generated from its
/// sections, tempo map, key and notes.
pub fn shown_with(chart: &SongChart, song: &Song<'_>, chart_item: Option<&midi_item::MidiItem>) -> Read {
    chart
        .text
        .as_deref()
        .and_then(|text| written(song.title, text).ok())
        .filter(|read| !read.summary.sections.is_empty())
        .or_else(|| chart_item.and_then(|item| from_chart_midi(song.title, item)))
        .unwrap_or_else(|| generated(song))
}

/// Ticks to a quarter the chords are detected at.
const PPQ: u32 = 960;

/// A key's name as a chart's header writes it: `C`, `Em`, `Bb`.
fn key_name(key: Key) -> String {
    format!("{}{}", key.root_name(), if key.minor { "m" } else { "" })
}

/// The chords `song`'s notes sound, spelt in its key.
fn chords(song: &Song<'_>) -> Vec<DetectedChord> {
    let ticks = |beats: f64| (beats * f64::from(PPQ)).round() as i64;
    let notes: Vec<MidiNote> = song
        .notes
        .iter()
        .map(|n| MidiNote::new(n.pitch, ticks(n.start), ticks(n.end), 0, n.velocity))
        .collect();
    // A minor key is spelt as its relative major.
    let spelling = song.key.map(|key| Key {
        root: if key.minor { (key.root + 3) % 12 } else { key.root },
        minor: false,
        ..key
    });
    let mut found = keyflow_lang::midi::import::chords_of(&notes, PPQ, spelling.map(|key| key.root_name()));
    found.sort_by_key(|c| c.start_ppq);
    found
}

/// What a bar from `start` to `end` (quarters) writes: the chords starting
/// in it, else the one still sounding, else nothing.
fn bar_chords(chords: &[DetectedChord], start: f64, end: f64) -> Vec<String> {
    let tick = |beats: f64| (beats * f64::from(PPQ)).round() as i64;
    let (from, to) = (tick(start), tick(end));
    let starting: Vec<String> = chords
        .iter()
        .filter(|c| c.start_ppq >= from && c.start_ppq < to)
        .map(|c| c.chord.normalized.clone())
        .collect();
    if !starting.is_empty() {
        return starting;
    }
    chords
        .iter()
        .rev()
        .find(|c| c.start_ppq < from && c.end_ppq > from)
        .map(|c| c.chord.normalized.clone())
        .into_iter()
        .collect()
}

/// A 0-based index as a 1-based number.
fn one_based(index: usize) -> u32 {
    u32::try_from(index).map_or(u32::MAX, |i| i.saturating_add(1))
}

/// A written chart, read: its sections and its bars as played.
///
/// # Errors
///
/// The text doesn't parse, as the parser says.
pub fn written(title: &str, text: &str) -> Result<Read, String> {
    let chart = read_chart(text)?;
    let count = chart.sections.first().filter(|first| first.section.section_type.is_compact());
    let count_in = count.map_or(0, |count| {
        let bars = count.section.measure_count.unwrap_or_else(|| count.measures().len());
        u32::try_from(bars).unwrap_or(u32::MAX)
    });
    let mut next = 1_i32;
    let mut sections = Vec::new();
    for (index, section) in chart.sections.iter().enumerate() {
        if index == 0 && count.is_some() {
            continue;
        }
        let bars = u32::try_from(section.measures().len()).unwrap_or(u32::MAX);
        sections.push(ChartSection {
            name: section.section.display_name(),
            first_bar: next,
            bars,
        });
        next = next.saturating_add(i32::try_from(bars).unwrap_or(i32::MAX));
    }
    let played = bar_times(&chart, BarClock::at(count_in_seconds(&chart, count_in)));
    let bars = played
        .iter()
        .enumerate()
        .map(|(index, bar)| ChartBar {
            bar: one_based(index),
            written: Some(one_based(bar.bar)),
            pass: Some(bar.pass),
            section: chart
                .sections
                .get(bar.section)
                .map(|s| s.section.display_name())
                .unwrap_or_default(),
            start: bar.start,
            end: bar.end,
        })
        .collect();
    let title = chart
        .metadata
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| title.to_string());
    Ok(Read {
        summary: ChartSummary {
            source: ChartSource::Chart,
            title,
            count_in,
            sections,
            text: text.to_string(),
        },
        bars,
    })
}

/// How long `bars` of count-in last at the chart's opening tempo and meter.
fn count_in_seconds(chart: &Chart, bars: u32) -> f64 {
    let bpm = chart.tempo.as_ref().map(|t| t.bpm).filter(|bpm| *bpm > 0.0).unwrap_or(DEFAULT_BPM);
    let (num, den) = chart
        .initial_time_signature
        .or(chart.time_signature)
        .map_or((4, 4), |ts| (ts.numerator, ts.denominator));
    let quarters = f64::from(num.max(1)) * 4.0 / f64::from(den.max(1));
    f64::from(bars) * quarters * 60.0 / bpm
}

/// The ruler (region lane) the song's sections are on: the one most named
/// regions are on, the default one on a tie.
fn sections_lane(regions: &[Region]) -> Option<u32> {
    let mut counts: BTreeMap<Option<u32>, usize> = BTreeMap::new();
    for region in regions.iter().filter(|r| !r.name.trim().is_empty()) {
        *counts.entry(region.lane).or_default() += 1;
    }
    counts
        .iter()
        .max_by_key(|(lane, n)| (**n, lane.is_none()))
        .and_then(|(lane, _)| *lane)
}

/// The bar `at` seconds falls in, on the song's timeline (1 the first).
fn bar_of(tempo: &TempoMap, at: f64) -> i32 {
    tempo.bar_at(Seconds(at + NEAR)).bar
}

/// The bar a span ending at `at` ends with: the one `at` falls in, or the
/// one before when `at` is on its barline.
fn last_bar_of(tempo: &TempoMap, at: f64) -> i32 {
    let position = tempo.bar_at(Seconds(at + NEAR));
    position.bar - i32::from(position.beat == 1 && position.fraction < 1e-3)
}

fn bar_start(tempo: &TempoMap, bar: i32) -> f64 {
    tempo
        .seconds_at_bar(BarPosition {
            bar,
            beat: 1,
            fraction: 0.0,
        })
        .0
}

/// A section's header in Keyflow's language: a section word by its
/// abbreviation (`Verse 1` is `VERSE`, numbered by the chart), else the
/// name as a custom section (`[Tag]`), with only what the bracket carries:
/// letters, digits, spaces and `' - & / .` (Keyflow's header stops at a
/// comma, so `[Ode to Joy, orchestrated here] 24` would be no header and
/// its bars the section before's; `keyflow_lang`'s chordsheet import keeps
/// the same set).
fn header(name: &str, bars: u32) -> String {
    let base = name
        .rsplit_once(' ')
        .filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit()))
        .map_or(name, |(base, _)| base)
        .trim();
    // One word: a name of several (`Bridge Instrumental`, `Breakdown -
    // Dropped`) is no section word, written as it is named.
    let word = !base.is_empty() && base.chars().all(char::is_alphanumeric);
    if word && matches!(SectionType::parse(base), Ok(kind) if !matches!(kind, SectionType::Custom(_))) {
        return format!("{} {bars}", base.to_uppercase());
    }
    let kept: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '\'' | '-' | '&' | '/' | '.') {
                c
            } else {
                ' '
            }
        })
        .collect();
    let shown = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    match shown.as_str() {
        "" => format!("[Bars] {bars}"),
        shown => format!("[{shown}] {bars}"),
    }
}

/// A bar with nothing in it: a space a beat, drawn as slashes.
fn empty_bar(meter: TimeSignature) -> String {
    vec![format!("s{}", meter.denominator.max(1)); meter.numerator.max(1) as usize].join(" ")
}

/// The chart generated from the song's sections and its tempo map.
pub fn generated(song: &Song<'_>) -> Read {
    generated_marked(song, &[])
}

/// [`generated`], each bar cued by the cues among `markers` ([`cue`]) that
/// fall in it: a structure chart (sections, bar numbers, tempo, meter and
/// the band's hits and stops) for a song with no chords written.
pub fn generated_marked(song: &Song<'_>, markers: &[Marker]) -> Read {
    let (title, regions, tempo) = (song.title, song.regions, song.tempo);
    let chords = chords(song);
    let lane = sections_lane(regions);
    let mut ordered: Vec<&Region> = regions.iter().filter(|r| r.lane == lane && !r.name.trim().is_empty()).collect();
    ordered.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Each section as (its name, first and last bar on the timeline).
    let mut spans: Vec<(String, i32, i32)> = Vec::new();
    for region in ordered {
        let from = bar_of(tempo, region.start);
        let to = last_bar_of(tempo, region.end);
        let from = spans.last().map_or(from, |(_, _, last)| from.max(last + 1));
        if to < from {
            continue;
        }
        if let Some((_, _, last)) = spans.last()
            && from > last + 1
        {
            spans.push((String::new(), last + 1, from - 1));
        }
        spans.push((region.name.trim().to_string(), from, to));
    }
    let first = spans.first().map_or(1, |(_, from, _)| *from);
    let count_in = u32::try_from(first - 1).unwrap_or(0);
    let opening_at = bar_start(tempo, first);
    let mut meter = tempo.signature_at(Seconds(opening_at + NEAR));
    let mut text = String::new();
    let title_shown = if title.trim().is_empty() { "Chart" } else { title.trim() };
    let _ = writeln!(text, "\\title \"{}\"", title_shown.replace('"', "'").replace(';', ","));
    let key = song.key.map(|key| format!(" #{}", key_name(key))).unwrap_or_default();
    let _ = writeln!(
        text,
        "{}bpm {}/{}{key}\n",
        tempo.tempo_at(Seconds(opening_at + NEAR)).round() as i64,
        meter.numerator,
        meter.denominator
    );
    if count_in > 0 {
        let _ = writeln!(text, "Count {count_in}");
    }
    let mut sections = Vec::new();
    let mut bars = Vec::new();
    for (name, from, to) in &spans {
        let count = u32::try_from(to - from + 1).unwrap_or(0);
        let _ = writeln!(text, "{}", header(name, count));
        sections.push(ChartSection {
            name: name.clone(),
            first_bar: from - first + 1,
            bars: count,
        });
        for bar in *from..=*to {
            let start = bar_start(tempo, bar);
            let here = tempo.signature_at(Seconds(start + NEAR));
            let mut line = String::new();
            if here != meter {
                let _ = write!(line, "T{}/{} ", here.numerator, here.denominator);
                meter = here;
            }
            let beats = |at: f64| tempo.beats_at(Seconds(at)).0;
            let sounding = bar_chords(&chords, beats(start), beats(bar_start(tempo, bar + 1)));
            if let Some(cues) = cues_in(markers, tempo, start, bar_start(tempo, bar + 1)) {
                let _ = write!(line, "\"{cues}\" ");
            }
            if sounding.is_empty() {
                line.push_str(&empty_bar(meter));
            } else if sounding.len() == 1 {
                line.push_str(&sounding[0]);
            } else {
                // Alone on a line, chords are a bar each: a barline keeps
                // them in one.
                let _ = write!(line, "{} |", sounding.join(" "));
            }
            let _ = writeln!(text, "{line}");
            bars.push(ChartBar {
                bar: u32::try_from(bar - first + 1).unwrap_or(0),
                written: None,
                pass: None,
                section: name.clone(),
                start,
                end: bar_start(tempo, bar + 1),
            });
        }
    }
    Read {
        summary: ChartSummary {
            source: ChartSource::Generated,
            title: title.to_string(),
            count_in,
            sections,
            text,
        },
        bars,
    }
}

/// One chord as the chart plays it: its symbol, from `start` to `end` seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedChord {
    pub name: String,
    pub start: f64,
    pub end: f64,
}

/// A written chart's chords as played, each where the bar's rhythm puts it
/// (`C // 'G / F /`: C on 1, G pushed to the and of 2, F on 4), a chord
/// held into the next bar lasting on, a rest ending it; a repeat's second
/// pass the next bars along (what a chord lane draws). Timed by `tempo`,
/// the song's tempo map, when given (bar 1 the bar after the count-in,
/// a beat inside a bar where the map has it), else by the chart's own
/// tempo from 0.
///
/// # Errors
///
/// The text doesn't parse, as the parser says.
pub fn written_chords(text: &str, tempo: Option<&TempoMap>) -> Result<Vec<TimedChord>, String> {
    use keyflow_lang::edit::{ChordBar, Slot};
    let chart = read_chart(text)?;
    let count = chart.sections.first().filter(|first| first.section.section_type.is_compact());
    let count_in = count.map_or(0, |count| {
        let bars = count.section.measure_count.unwrap_or_else(|| count.measures().len());
        u32::try_from(bars).unwrap_or(u32::MAX)
    });
    // The bars as drawn (no count-in): what a played bar's index names.
    let drawn: Vec<&chord_chart::Measure> = keyflow_lang::edit::bars(&chart);
    let own = bar_times(&chart, BarClock::at(count_in_seconds(&chart, count_in)));
    // On the song's clock: every bar's start from its tempo map.
    let song_bar = |n: usize| {
        let bar = i32::try_from(n)
            .unwrap_or(i32::MAX)
            .saturating_add(i32::try_from(count_in).unwrap_or(0))
            .saturating_add(1);
        tempo.map_or(0.0, |tempo| {
            tempo
                .seconds_at_bar(BarPosition {
                    bar,
                    beat: 1,
                    fraction: 0.0,
                })
                .0
        })
    };
    let starts: Vec<f64> = (0..=own.len()).map(song_bar).collect();
    let played = match tempo {
        Some(_) => bar_times(
            &chart,
            BarClock {
                downbeat: starts[0],
                measured: Some(&starts),
            },
        ),
        None => own,
    };
    // A place in a bar (ticks of a whole note in) as seconds.
    let at = |bar: &keyflow_lang::text::bar_times::BarTime, tick: u32, length: u32| match tempo {
        Some(tempo) => {
            let from = tempo.beats_at(Seconds(bar.start)).0;
            tempo
                .seconds_at(time::Beats(
                    from + f64::from(tick) * 4.0 / f64::from(keyflow_lang::edit::music::TICKS_PER_WHOLE),
                ))
                .0
        }
        None => bar.start + (bar.end - bar.start) * f64::from(tick) / f64::from(length.max(1)),
    };
    let mut out: Vec<TimedChord> = Vec::new();
    // Whether the last chord is still sounding where the bar starts.
    let mut sounding = false;
    for bar in &played {
        let Some(measure) = drawn.get(bar.bar) else { continue };
        let (line, written) = (ChordBar::from_measure(measure), keyflow_lang::edit::chords::written(measure));
        if line.locked.is_some() {
            // Not one after another: the bar's chords share it evenly.
            let each = (bar.end - bar.start) / written.len().max(1) as f64;
            for (n, chord) in written.iter().enumerate() {
                let start = bar.start + each * n as f64;
                out.push(TimedChord {
                    name: chord.full_symbol.clone(),
                    start,
                    end: start + each,
                });
            }
            sounding = !written.is_empty();
            continue;
        }
        let mut names = written.iter().map(|chord| chord.full_symbol.clone());
        let mut tick = 0;
        for event in &line.events {
            let (from, to) = (tick, tick + event.duration.ticks());
            tick = to;
            let (start, end) = (at(bar, from, line.length), at(bar, to, line.length));
            match &event.slot {
                Slot::Chord(token) => {
                    let name = names
                        .next()
                        .unwrap_or_else(|| token.trim_start_matches(['\'', '>', '.', '!', '^']).to_owned());
                    // The same chord hit again where it already sounds is a
                    // new hit: a chord of its own.
                    out.push(TimedChord { name, start, end });
                    sounding = true;
                }
                Slot::Hold => match out.last_mut() {
                    Some(last) if sounding => last.end = end,
                    _ => {}
                },
                // A space (`s4`) is silent too, only not drawn.
                Slot::Rest | Slot::Space => sounding = false,
            }
        }
    }
    Ok(out)
}

/// The chords the song's own chart plays: its written text's, else its
/// chart item's (the chart as notated MIDI). None written: no chords.
pub fn chords_written(chart: &SongChart, chart_item: Option<&midi_item::MidiItem>, tempo: Option<&TempoMap>) -> Vec<TimedChord> {
    let text = chart
        .text
        .clone()
        .or_else(|| chart_item.and_then(|item| chart_midi::read(item).ok()));
    text.and_then(|text| written_chords(&text, tempo).ok()).unwrap_or_default()
}

/// A chord symbol's root and its notes, as pitch classes (C the lowest bit),
/// a slash bass among them; a numeral read in `key`. None: no such chord.
#[must_use]
pub fn chord_pitches(name: &str, key: Option<Key>) -> Option<(u8, u16)> {
    let chord = chord_chart::Chord::parse(&chord_chart::Lexer::new(name.to_owned()).tokenize()).ok()?;
    let key = key.map(|key| {
        let root = chord_chart::MusicalNote::from_semitone(key.root, key.sharps);
        if key.minor {
            chord_chart::Key::minor(root)
        } else {
            chord_chart::Key::major(root)
        }
    });
    let root = chord.root_note(key.as_ref())?.semitone % 12;
    let bass = chord
        .bass
        .as_ref()
        .and_then(|bass| bass.resolve(key.as_ref()))
        .map(|bass| bass.semitone % 12);
    let notes = chord.pitch_classes().into_iter().map(|interval| (root + interval) % 12).chain(bass);
    Some((root, notes.fold(0, |set, note| set | 1 << note)))
}

#[cfg(test)]
mod tests;
