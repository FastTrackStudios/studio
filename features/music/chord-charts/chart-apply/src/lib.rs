//! A song's chart laid over it, as old Studio laid the `.kf` beside a song
//! when it prepared it (`engine-core/src/prepare.rs:735` calling
//! `engine-domain/src/keyflow/from_chart.rs` `rebuild_from_chart`, on
//! `setlist/chart_import.rs` `chart_to_layout`, at `6985ad98f`): the
//! song's tempo map, sections, key and song markers as the chart says,
//! worked out as the project's own actions, one step.
//!
//! - **Its bars as played** (`keyflow_lang::text::bar_times`): a repeat's
//!   second pass is the next bars along, the chart's tempo changes and
//!   meters on their bars, bar 1 after a leading `Count` section (its bars
//!   at the opening tempo and meter; none, and bar 1 is at 0).
//! - **The tempo map**: the opening tempo and meter, a point on each
//!   played bar whose tempo or meter differs from the bar before, and one
//!   where a tempo changes inside a bar (`C // ->60bpm G //`), at its
//!   beat: every beat where the chart puts it.
//! - **Sections**: each run of played bars from one chart section is a
//!   region on the SECTIONS ruler lane, named as old Studio named a
//!   section region (`keyflow/actions.rs:927` `section_name`): its kind's
//!   abbreviation (`VS`), numbered when the kind comes back (`VS 1`,
//!   `VS 2`), lettered when it follows itself (`VS A`, `VS B`), both
//!   (`VS 1A`); a section with a name of its own (`[End]`) is named so;
//!   coloured by its kind (`chord_chart::sections::colors_for_section_type`,
//!   the bright shade, as old `section_type_color`). A count-in isn't a
//!   section: it's the `COUNT-IN` marker.
//! - **The song**: a region on the SONG lane named for the song, from 0 to
//!   the end; `COUNT-IN` at 0, `SONGSTART` after the count-in, `SONGEND`
//!   where the last bar ends, `=END` four seconds after it (old
//!   `demo.rs:421`: the ring-out), on the MARKS lane, in old Studio's
//!   colours (`MarkerKind::rgb`). The song's length follows `=END`.
//! - **The key**: the chart's opening key from 0, and each key change
//!   from the first bar it's played on (a change is written in a section,
//!   at a bar of it: `CH 2 #D` at the chorus's first, `#D` after the
//!   verse's last bars at the end of the verse). Old Studio read that bar
//!   as one counted from the chart's start, so a key change in a section's
//!   header landed at the song's start: a fault, not copied.
//! - **The lyrics**, when a synced `.lrc` comes with the chart (old
//!   Studio's `prepare.rs:139` `stamp_lyrics`): its lines from the song's
//!   start (SONGSTART), the last held to the song's end, moved so its
//!   anchor (`[#anchor: …]`, `lyrics::Anchor`) lands where it says; on the
//!   Keyflow folder's Lyrics track as lyric events ([`lyrics_item`]).
//! - **The chart**: its text, kept in the song (`song_chart::SongChart`),
//!   and reflected as MIDI ([`midi`]): one item of the chart's role on the
//!   Keyflow folder's CHORD track (made if missing), its chords, symbols,
//!   sections and key.
//!
//! **A song that has regions or a tempo map already**: the chart wins, as
//! old Studio's `clear_chart_structure` did: the song markers, the regions
//! on the first lane (the SONG one, or no lane) and the SECTIONS lane, and
//! the tempo map are replaced; the song's other regions and markers stay.
//! Laid again over a song it was laid over, nothing changes: no actions.
//!
//! **Where it differs from old Studio**, each a fault there: old stamped
//! the chart's meters at its one tempo, its tempo changes left out, while
//! it laid the sections from the bars as played at their tempos; here the
//! tempo changes are on the map too, so its bars meet the sections. Old
//! took `chart.tempo`, the tempo in force at the chart's end, as its
//! tempo; here it's the opening one. Old made the count-in a region; here
//! it's the `COUNT-IN` marker alone, as the guide reads it.
//!
//! Text that doesn't read as a chart, or reads as one with no bars, isn't
//! laid ([`NotApplied`]): Keyflow reads almost anything, so text that
//! isn't a chart reads as one with no sections.

pub mod colours;
pub mod midi;
pub mod parts;

use std::collections::BTreeMap;

use chord_chart::chart::bar_tempos;
use chord_chart::sections::SectionType;
use chord_chart::{Chart, ScaleMode};
use item::{ItemAction, ItemId};
use keyflow_lang::text::bar_times::{BarClock, BarTime, DEFAULT_BPM, bar_times};
use keyflow_lang::text::chart::parse_chart;
use marker::{MarkId, Marker, MarkerAction, Marks, Region, Role, roles};
use project::{ProjectAction, ProjectState};
use song_chart::{ChartApplied, SongChartAction};
use song_key::{Key, KeyChange, SongKeyAction};
use tempo_map::{TempoAction, TempoMap, TempoPoint, TempoShape, TimeSignature};
use time::Seconds;
use track::{Track, TrackAction, TrackId};

/// The ruler lane the song's region is on (old `CoreLane::Song`).
pub const SONG_LANE: u32 = roles::SONG_LANE;
/// The ruler lane its sections are on (old `CoreLane::Sections`).
pub const SECTIONS_LANE: u32 = roles::SECTIONS_LANE;
/// The ruler lane its song markers are on (old `CoreLane::Marks`).
pub const MARKS_LANE: u32 = roles::MARKS_LANE;
/// The three lanes' names, by lane number (old `CoreLane::display_name`).
pub const LANE_NAMES: [&str; 3] = roles::LANE_NAMES;

pub const COUNT_IN: &str = Role::CountIn.name();
pub const SONG_START: &str = Role::SongStart.name();
pub const SONG_END: &str = Role::SongEnd.name();
pub const END: &str = "=END";
/// How long after the last bar `=END` is, seconds (old `demo.rs:421`).
pub const RING_OUT: f64 = 4.0;

/// Two times this close are one, seconds (old `TOUCH_EPSILON_SECONDS`).
const TOUCHING: f64 = 1e-6;

/// Why a chart wasn't laid over the song.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotApplied {
    #[error("the chart doesn't read: {0}")]
    DoesNotRead(String),
    #[error("the chart has no bars to lay out")]
    NoBars,
}

/// One section as the chart lays it.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// Its region's name.
    pub name: String,
    pub start: f64,
    pub end: f64,
    /// Its bars as played.
    pub bars: u32,
    /// `0xRRGGBB`, its kind's.
    pub color: u32,
}

/// A chart laid out in time.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The chart's own title, when it gives one.
    pub title: Option<String>,
    pub tempo: TempoMap,
    pub key: Option<Key>,
    /// The key changes after the opening key, in time order.
    pub key_changes: Vec<KeyChange>,
    /// Where bar 1 is, seconds: the count-in's length.
    pub song_start: f64,
    /// Where the last bar ends.
    pub song_end: f64,
    pub sections: Vec<Section>,
    /// Its chords on their bars as played, in quarter notes on [`tempo`](Self::tempo).
    pub chords: Vec<midi::Voiced>,
    /// Its bars where the chart's MIDI has them: the count-in's, then each
    /// as played, in quarter notes on [`tempo`](Self::tempo).
    pub bars: Vec<chart_midi::PlacedBar>,
}

impl Layout {
    /// Where the song ends, `=END`: the ring-out after the last bar.
    pub fn end(&self) -> f64 {
        self.song_end + RING_OUT
    }
}

impl Layout {
    /// It laid on `tempo`, a song's own, in place of the chart's: each bar on
    /// the same beat, at the time the song has that beat.
    fn on(mut self, tempo: &TempoMap) -> Layout {
        if self.tempo == *tempo {
            return self;
        }
        let was = std::mem::replace(&mut self.tempo, tempo.clone());
        let at = |seconds: f64| {
            let there = tempo.seconds_at(was.beats_at(Seconds(seconds))).0;
            // The same place, not one a rounding off it.
            if (there - seconds).abs() < TOUCHING { seconds } else { there }
        };
        self.song_start = at(self.song_start);
        self.song_end = at(self.song_end);
        for section in &mut self.sections {
            (section.start, section.end) = (at(section.start), at(section.end));
        }
        for change in &mut self.key_changes {
            change.at = at(change.at);
        }
        self
    }
}

/// What laying a chart over a song takes, and what it came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// Empty when the song is laid out so already.
    pub actions: Vec<ProjectAction>,
    pub applied: ChartApplied,
    pub layout: Layout,
}

/// The chart in `text`, laid out.
///
/// # Errors
///
/// [`NotApplied`]: the text doesn't read, or has no bars.
pub fn layout(text: &str) -> Result<Layout, NotApplied> {
    let chart = parse_chart(text).map_err(NotApplied::DoesNotRead)?;
    laid_out(&chart)
}

fn laid_out(chart: &Chart) -> Result<Layout, NotApplied> {
    let opening = Opening::of(chart);
    let song_start = f64::from(count_in_bars(chart)) * opening.bar_seconds();
    let played = bar_times(chart, BarClock::at(song_start));
    let (Some(first), Some(last)) = (played.first(), played.last()) else {
        return Err(NotApplied::NoBars);
    };
    debug_assert!((first.start - song_start).abs() < TOUCHING);
    let tempo = tempo_map(chart, &played, opening);
    let keys = key_changes(chart, &played);
    let key = chart.initial_key.as_ref().map(key_of);
    let mut key_changes: Vec<KeyChange> = Vec::new();
    for (k, changed) in &keys {
        let (at, changed) = (played[*k].start, key_of(changed));
        let before = key_changes.last().map(|c| c.key).or(key);
        if at > TOUCHING && before != Some(changed) {
            key_changes.retain(|c| (c.at - at).abs() > TOUCHING);
            key_changes.push(KeyChange { at, key: changed });
        }
    }
    let beats_at = |at: f64| tempo.beats_at(Seconds(at)).0;
    let count = chart
        .sections
        .first()
        .filter(|s| s.section.section_type.is_compact())
        .map_or(0, |s| s.measures().len());
    let mut bars: Vec<chart_midi::PlacedBar> = (0..count)
        .map(|index| chart_midi::PlacedBar {
            section: 0,
            index,
            pass: 1,
            at: beats_at(index as f64 * opening.bar_seconds()),
        })
        .collect();
    // The first time a bar is played is the one the chart is read back from:
    // a second ending's, on the repeat's second pass.
    let mut times: BTreeMap<(usize, usize), u32> = BTreeMap::new();
    bars.extend(played.iter().map(|bar| {
        let pass = times.entry((bar.section, bar.index)).and_modify(|times| *times += 1).or_insert(1);
        chart_midi::PlacedBar {
            section: bar.section,
            index: bar.index,
            pass: *pass,
            at: beats_at(bar.start),
        }
    }));
    Ok(Layout {
        bars,
        title: chart.metadata.title.clone().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()),
        chords: midi::voiced(chart, &played, &tempo),
        tempo,
        key,
        key_changes,
        song_start,
        song_end: last.end,
        sections: sections(chart, &played),
    })
}

/// The chart in `text` laid over `state`: the actions that make the song
/// as it says, one step, given fresh ids for the regions and markers it
/// adds. `title` names the song's region when the chart has no title.
///
/// # Errors
///
/// [`NotApplied`]: the text doesn't read, or has no bars; nothing changes.
pub fn apply(text: &str, title: &str, state: &ProjectState, fresh: &mut dyn FnMut() -> u64) -> Result<Applied, NotApplied> {
    apply_with_lyrics(text, None, title, state, fresh)
}

/// [`apply`], the song's tempo left as it is: the chart's bars are laid on
/// the song's own tempo map, so its sections and keys stay on the song's bars
/// whatever the chart says of its tempo.
///
/// # Errors
///
/// [`NotApplied`]: the text doesn't read, or has no bars; nothing changes.
pub fn apply_on_its_tempo(text: &str, title: &str, state: &ProjectState, fresh: &mut dyn FnMut() -> u64) -> Result<Applied, NotApplied> {
    Ok(lay(layout(text)?.on(&state.tempo), text, None, title, state, fresh))
}

/// [`apply`], and the synced lyrics `lrc` (an `.lrc`'s text) with it
/// ([`lyrics_item`]).
///
/// # Errors
///
/// [`NotApplied`]: the text doesn't read, or has no bars; nothing changes.
pub fn apply_with_lyrics(
    text: &str,
    lrc: Option<&str>,
    title: &str,
    state: &ProjectState,
    fresh: &mut dyn FnMut() -> u64,
) -> Result<Applied, NotApplied> {
    Ok(lay(layout(text)?, text, lrc, title, state, fresh))
}

/// `layout` (`text`'s) laid over `state`.
fn lay(layout: Layout, text: &str, lrc: Option<&str>, title: &str, state: &ProjectState, fresh: &mut dyn FnMut() -> u64) -> Applied {
    let mut actions = Vec::new();
    if state.chart.text.as_deref() != Some(text) {
        actions.push(ProjectAction::SongChart(SongChartAction::SetChart { text: text.to_string() }));
    }
    if state.tempo != layout.tempo {
        actions.push(ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
            bpm: layout.tempo.bpm,
            signature: layout.tempo.signature,
            points: layout.tempo.points().to_vec(),
        }));
    }
    if let Some(key) = layout.key {
        let mut wanted = vec![KeyChange { at: 0.0, key }];
        wanted.extend(layout.key_changes.iter().copied());
        if state.key.changes() != wanted.as_slice() {
            actions.extend(
                state
                    .key
                    .changes()
                    .iter()
                    .map(|change| ProjectAction::SongKey(SongKeyAction::RemoveKeyChange { at: change.at })),
            );
            actions.extend(
                wanted
                    .into_iter()
                    .map(|change| ProjectAction::SongKey(SongKeyAction::SetKeyChange { change })),
            );
        }
    }
    let marks = marks(&layout, layout.title.as_deref().unwrap_or(title), &state.marks, fresh);
    // A section's own levels go where the chart puts it.
    let moved: Vec<MarkerAction> = marks
        .iter()
        .filter_map(|action| match action {
            ProjectAction::Marker(action) => Some(action.clone()),
            _ => None,
        })
        .collect();
    let rides = state.rides_carried(&moved);
    actions.extend(marks);
    actions.extend(rides.map(ProjectAction::from));
    let mut used: Vec<u64> = Vec::new();
    let mut fresh_once = || {
        let id = new_id(fresh, |id| used.contains(&id));
        used.push(id);
        id
    };
    let (track_actions, folder) = keyflow_folder(state, &mut fresh_once);
    actions.extend(track_actions);
    let charted = state.apply_all(&actions).unwrap_or_else(|_| state.clone());
    let chart_actions = chart_item(&layout, text, &charted, folder, &mut fresh_once);
    actions.extend(chart_actions);
    let charted = state.apply_all(&actions).unwrap_or_else(|_| state.clone());
    actions.extend(folder_view(&layout, text, &charted, folder, &mut fresh_once));
    // Its parts beside it, each on a track of its own (#1139).
    if let Ok(chart) = parse_chart(text) {
        let charted = state.apply_all(&actions).unwrap_or_else(|_| state.clone());
        // Where it writes in the bass clef: a section in it, or a chart that is.
        let bass_bars: Vec<(i64, bool)> = layout
            .bars
            .iter()
            .map(|bar| {
                let clef = chart
                    .sections
                    .get(bar.section)
                    .and_then(|section| section.clef)
                    .or(chart.initial_clef);
                (
                    (bar.at * midi_item::TICKS_PER_QUARTER as f64).round() as i64,
                    clef == Some(chord_chart::chart::ChartClef::Bass),
                )
            })
            .collect();
        let bass_at = |tick: i64| {
            bass_bars
                .iter()
                .take_while(|(at, _)| *at <= tick)
                .last()
                .is_some_and(|(_, bass)| *bass)
        };
        let bars: Vec<i64> = bass_bars.iter().map(|(at, _)| *at).collect();
        let seconds = |tick: i64| {
            layout
                .tempo
                .seconds_at(time::Beats(tick as f64 / midi_item::TICKS_PER_QUARTER as f64))
                .0
        };
        actions.extend(parts::items(
            &chart_midi::write(&chart, &layout.bars),
            (&bass_at, &bars, &seconds),
            &charted,
            folder,
            &mut fresh_once,
        ));
    }
    if let Some(lrc) = lrc {
        let charted = state.apply_all(&actions).unwrap_or_else(|_| state.clone());
        actions.extend(lyrics_item(lrc, &layout, &charted, folder, &mut fresh_once));
    }
    let applied = ChartApplied {
        sections: u32::try_from(layout.sections.len()).unwrap_or(u32::MAX),
        bpm: layout.tempo.bpm,
        song_start: layout.song_start,
    };
    Applied { actions, applied, layout }
}

/// The tempo and meter the chart opens in.
#[derive(Debug, Clone, Copy)]
struct Opening {
    bpm: f64,
    meter: TimeSignature,
}

impl Opening {
    /// As `bar_times` reads them: the tempo the first change moved away
    /// from (`chart.tempo` is the one in force at the end), the meter the
    /// chart opens in.
    fn of(chart: &Chart) -> Opening {
        let tempo = match chart.tempo_changes.first() {
            Some(first) => first.from_tempo.as_ref(),
            None => chart.tempo.as_ref(),
        };
        let bpm = tempo.map(|t| t.bpm).filter(|bpm| *bpm > 0.0).unwrap_or(DEFAULT_BPM);
        let meter = chart
            .initial_time_signature
            .or(chart.time_signature)
            .map_or(TimeSignature::COMMON, |ts| meter(ts.numerator, ts.denominator));
        Opening { bpm, meter }
    }

    fn bar_seconds(self) -> f64 {
        quarters(self.meter) * 60.0 / self.bpm
    }
}

/// A meter, a missing one (0) read as 4/4 as `bar_times` reads it.
fn meter(numerator: u32, denominator: u32) -> TimeSignature {
    if numerator == 0 || denominator == 0 {
        TimeSignature::COMMON
    } else {
        TimeSignature::new(numerator, denominator)
    }
}

/// A bar of `meter` in quarter notes: what the tempo counts.
fn quarters(meter: TimeSignature) -> f64 {
    f64::from(meter.numerator) * 4.0 / f64::from(meter.denominator)
}

/// The bars of a leading `Count` section: as many as it says, else as many
/// as it writes (as `chart_reader::written` counts them).
fn count_in_bars(chart: &Chart) -> u32 {
    chart
        .sections
        .first()
        .filter(|first| first.section.section_type.is_compact())
        .map_or(0, |count| {
            let bars = count.section.measure_count.unwrap_or_else(|| count.measures().len());
            u32::try_from(bars).unwrap_or(u32::MAX)
        })
}

/// The meter a played bar is written in.
fn bar_meter(chart: &Chart, bar: &BarTime) -> TimeSignature {
    chart
        .sections
        .get(bar.section)
        .and_then(|section| section.measures().get(bar.index))
        .map_or(TimeSignature::COMMON, |measure| {
            meter(measure.time_signature.0.into(), measure.time_signature.1.into())
        })
}

/// A tempo to a millionth of a beat a minute.
fn tidy(bpm: f64) -> f64 {
    (bpm * 1e6).round() / 1e6
}

/// How long before a step the tempo it steps from is reached, seconds: a
/// tempo map has one tempo at one time.
const JUST_BEFORE: f64 = 1e-5;

/// The opening tempo and meter, a point on each bar whose tempo or meter
/// differs from the bar before (its meter given only where it changes),
/// one at each tempo change inside a bar, and one where a gradual change
/// starts and one where it ends.
fn tempo_map(chart: &Chart, played: &[BarTime], opening: Opening) -> TempoMap {
    let tempos = bar_tempos(chart, opening.bpm);
    let (mut bpm, mut slope, mut meter) = (opening.bpm, 0.0_f64, opening.meter);
    let mut points = Vec::new();
    let mut end = 0.0;
    for bar in played {
        let this_meter = bar_meter(chart, bar);
        let mut signature = (this_meter != meter).then_some(this_meter);
        meter = this_meter;
        let mut at = bar.start;
        for stretch in tempos.get(bar.section).and_then(|bars| bars.get(bar.index)).into_iter().flatten() {
            let jumps = (stretch.from - bpm).abs() > 1e-6;
            if jumps && slope != 0.0 {
                points.push(TempoPoint::new(at - JUST_BEFORE, tidy(bpm)));
            }
            if signature.is_some() || jumps || (stretch.slope() - slope).abs() > 1e-6 {
                points.push(TempoPoint {
                    signature: signature.take(),
                    shape: if stretch.from == stretch.to {
                        TempoShape::Hold
                    } else {
                        TempoShape::Linear
                    },
                    ..TempoPoint::new(at, tidy(stretch.from))
                });
            }
            (bpm, slope) = (stretch.to, stretch.slope());
            at += stretch.seconds();
        }
        end = at;
    }
    if slope != 0.0 {
        points.push(TempoPoint::new(end, tidy(bpm)));
    }
    TempoMap::from_points(opening.bpm, opening.meter, points)
}

/// The key changes heard as `chart` is played, each with the played bar
/// it's first heard from. A bar is in the key written last before it (or on
/// it), so one played again after a jump back is in its own key again, not
/// the one the jump was made from.
fn key_changes<'c>(chart: &'c Chart, played: &[BarTime]) -> Vec<(usize, &'c chord_chart::Key)> {
    // Each written change's place, `(section, bar in it)`, in written order.
    let mut changes: Vec<((usize, usize), &chord_chart::Key)> = chart
        .key_changes
        .iter()
        .map(|change| {
            let bar = usize::try_from(change.position.total_duration.measure.max(0)).unwrap_or(0);
            ((change.section_index, bar), &change.to_key)
        })
        .collect();
    changes.sort_by_key(|(place, _)| *place);
    let mut out = Vec::new();
    // How many of the changes are behind the bar last played.
    let mut heard = 0;
    for (k, bar) in played.iter().enumerate() {
        let behind = changes.partition_point(|(place, _)| *place <= (bar.section, bar.index));
        if behind != heard {
            let key = match behind {
                0 => chart.initial_key.as_ref(),
                n => Some(changes[n - 1].1),
            };
            out.extend(key.map(|key| (k, key)));
            heard = behind;
        }
    }
    out
}

/// The chart's opening key, as the song keeps one.
fn key_of(key: &chord_chart::Key) -> Key {
    let (root, sharps) = Key::parse_root(&key.root.name).unwrap_or((key.root.semitone % 12, false));
    Key {
        root,
        minor: key.mode == ScaleMode::aeolian(),
        sharps,
    }
}

/// One run of played bars from one chart section.
struct Run {
    kind: SectionType,
    start: f64,
    end: f64,
    bars: u32,
}

/// The chart's sections as played, named.
fn sections(chart: &Chart, played: &[BarTime]) -> Vec<Section> {
    let mut runs: Vec<(usize, Run)> = Vec::new();
    for bar in played {
        match runs.last_mut() {
            Some((section, run)) if *section == bar.section => {
                run.end = bar.end;
                run.bars += 1;
            }
            _ => {
                let kind = chart
                    .sections
                    .get(bar.section)
                    .map_or(SectionType::Custom(String::new()), |s| s.section.section_type.clone());
                runs.push((
                    bar.section,
                    Run {
                        kind,
                        start: bar.start,
                        end: bar.end,
                        bars: 1,
                    },
                ));
            }
        }
    }
    let runs: Vec<Run> = runs.into_iter().map(|(_, run)| run).collect();
    let names = names(&runs);
    runs.into_iter()
        .zip(names)
        .map(|(run, name)| Section {
            color: rgb(&chord_chart::sections::colors_for_section_type(&run.kind).bright),
            name,
            start: run.start,
            end: run.end,
            bars: run.bars,
        })
        .collect()
}

/// A palette colour as `0xRRGGBB`.
fn rgb(color: &color_palette::Color) -> u32 {
    (u32::from(color.r()) << 16) | (u32::from(color.g()) << 8) | u32::from(color.b())
}

/// Each run's region name, as old Studio's `normalized_section_updates`
/// numbered them: by kind, the runs that touch one another one group,
/// lettered within it; the groups numbered when there's more than one. A
/// section with a name of its own keeps it, unnumbered.
fn names(runs: &[Run]) -> Vec<String> {
    let mut names: Vec<String> = runs
        .iter()
        .map(|run| match &run.kind {
            SectionType::Custom(name) => name.trim().to_string(),
            kind => kind.abbreviation(),
        })
        .collect();
    let mut done = vec![false; runs.len()];
    for first in 0..runs.len() {
        if done[first] || matches!(runs[first].kind, SectionType::Custom(_)) {
            continue;
        }
        let same: Vec<usize> = (first..runs.len()).filter(|k| runs[*k].kind == runs[first].kind).collect();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for k in same {
            done[k] = true;
            match groups.last_mut() {
                Some(group) if group.last().is_some_and(|prev| (runs[*prev].end - runs[k].start).abs() <= TOUCHING) => group.push(k),
                _ => groups.push(vec![k]),
            }
        }
        let numbered = groups.len() > 1;
        for (g, group) in groups.iter().enumerate() {
            for (letter, k) in group.iter().enumerate() {
                let base = runs[*k].kind.abbreviation();
                names[*k] = match (numbered, group.len() > 1) {
                    (false, false) => base,
                    (false, true) => format!("{base} {}", letters(letter)),
                    (true, false) => format!("{base} {}", g + 1),
                    (true, true) => format!("{base} {}{}", g + 1, letters(letter)),
                };
            }
        }
    }
    names
}

/// `A`…`Z`, `AA`… (old `alpha_suffix`).
fn letters(mut n: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(char::from(b'A' + u8::try_from(n % 26).unwrap_or(0)));
        n /= 26;
        if n == 0 {
            break;
        }
        n -= 1;
    }
    out.iter().rev().collect()
}

/// Whether `name` is one of the song markers the chart lays.
fn is_song_marker(name: &str) -> bool {
    [COUNT_IN, SONG_START, SONG_END, END]
        .iter()
        .any(|m| name.trim().eq_ignore_ascii_case(m))
}

/// Whether `region` is on a lane the chart lays: the song's (the first,
/// which a region with no lane is on) or the sections'.
fn is_laid_region(region: &Region) -> bool {
    matches!(region.lane, None | Some(SONG_LANE) | Some(SECTIONS_LANE))
}

/// A region or marker as laid, its id aside.
type Mark = (String, f64, f64, Option<u32>, Option<u32>);

/// The song markers' colours, `0xRRGGBB` (old `MarkerKind::rgb`).
fn marker_color(name: &str) -> u32 {
    match name {
        COUNT_IN => 0x00EC_4899,
        SONG_START => 0x0022_C55E,
        SONG_END => 0x0047_5569,
        _ => 0x00DC_2626,
    }
}

/// The song's region and markers and its sections, as `marks` should
/// have them: the actions taking out what's there and laying them, or
/// none when they're there already; the ruler lanes named.
fn marks(layout: &Layout, title: &str, marks: &Marks, fresh: &mut dyn FnMut() -> u64) -> Vec<ProjectAction> {
    let song = if title.trim().is_empty() { "Song" } else { title.trim() };
    let mut regions = vec![Region {
        lane: Some(SONG_LANE),
        ..Region::new(MarkId(0), 0.0, layout.end(), song)
    }];
    regions.extend(layout.sections.iter().map(|section| Region {
        lane: Some(SECTIONS_LANE),
        color: Some(section.color),
        ..Region::new(MarkId(0), section.start, section.end, section.name.clone())
    }));
    let markers: Vec<Marker> = [
        (COUNT_IN, 0.0),
        (SONG_START, layout.song_start),
        (SONG_END, layout.song_end),
        (END, layout.end()),
    ]
    .into_iter()
    .map(|(name, at)| Marker {
        lane: Some(MARKS_LANE),
        color: Some(marker_color(name)),
        ..Marker::new(MarkId(0), at, name)
    })
    .collect();

    let shape = |regions: &mut dyn Iterator<Item = Mark>| {
        let mut list: Vec<Mark> = regions.collect();
        list.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0)));
        list
    };
    let had_regions: Vec<&Region> = marks.regions().iter().filter(|r| is_laid_region(r)).collect();
    let had_markers: Vec<&Marker> = marks.markers().iter().filter(|m| is_song_marker(&m.name)).collect();
    let had = shape(
        &mut had_regions
            .iter()
            .map(|r| (r.name.clone(), r.start, r.end, r.lane, r.color))
            .chain(had_markers.iter().map(|m| (m.name.clone(), m.at, m.at, m.lane, m.color))),
    );
    let wanted = shape(
        &mut regions
            .iter()
            .map(|r| (r.name.clone(), r.start, r.end, r.lane, r.color))
            .chain(markers.iter().map(|m| (m.name.clone(), m.at, m.at, m.lane, m.color))),
    );

    let mut actions = Vec::new();
    for (lane, name) in LANE_NAMES.iter().enumerate() {
        if marks.lanes().get(lane).map(String::as_str) != Some(*name) {
            actions.push(ProjectAction::Marker(MarkerAction::NameRulerLane {
                lane: u32::try_from(lane).unwrap_or(u32::MAX),
                name: (*name).to_string(),
            }));
        }
    }
    if had == wanted {
        return actions;
    }
    let used = |id: u64| marks.regions().iter().any(|r| r.id.0 == id) || marks.markers().iter().any(|m| m.id.0 == id);
    let mut id = || MarkId(new_id(fresh, used));
    // The chart's sections are the song's regions, never a copy: a region
    // the chart still lays keeps its id, changed in place; only one the
    // chart no longer has goes, and only a new one is made.
    for lane in [SONG_LANE, SECTIONS_LANE] {
        let on = |r: &&Region| r.lane.unwrap_or(SONG_LANE) == lane;
        let had: Vec<&Region> = had_regions.iter().copied().filter(on).collect();
        let wanted: Vec<&Region> = regions.iter().filter(on).collect();
        for (want, kept) in paired(&wanted, &had, |r| r.name.as_str()) {
            match kept {
                Some(had) => actions.extend(region_changes(had, want)),
                None => actions.push(ProjectAction::Marker(MarkerAction::AddRegion {
                    region: Region {
                        id: id(),
                        ..(*want).clone()
                    },
                })),
            }
        }
        let kept: Vec<MarkId> = paired(&wanted, &had, |r| r.name.as_str())
            .into_iter()
            .filter_map(|(_, had)| had.map(|r| r.id))
            .collect();
        actions.extend(
            had.iter()
                .filter(|r| !kept.contains(&r.id))
                .map(|r| ProjectAction::Marker(MarkerAction::RemoveRegion { id: r.id })),
        );
    }
    for (want, kept) in paired(&markers.iter().collect::<Vec<_>>(), &had_markers, |m| m.name.as_str()) {
        match kept {
            Some(had) => actions.extend(marker_changes(had, want)),
            None => actions.push(ProjectAction::Marker(MarkerAction::AddMarker {
                marker: Marker { id: id(), ..want.clone() },
            })),
        }
    }
    let kept: Vec<MarkId> = paired(&markers.iter().collect::<Vec<_>>(), &had_markers, |m| m.name.as_str())
        .into_iter()
        .filter_map(|(_, had)| had.map(|m| m.id))
        .collect();
    actions.extend(
        had_markers
            .iter()
            .filter(|m| !kept.contains(&m.id))
            .map(|m| ProjectAction::Marker(MarkerAction::RemoveMarker { id: m.id })),
    );
    actions
}

/// Each of `wanted` with the one of `had` it is: the same name first (the
/// earliest unmatched), then what's left in order. None: a new one.
fn paired<'a, T>(wanted: &[&'a T], had: &[&'a T], name: impl Fn(&T) -> &str) -> Vec<(&'a T, Option<&'a T>)> {
    let mut taken = vec![false; had.len()];
    let mut pairs: Vec<(&'a T, Option<usize>)> = wanted
        .iter()
        .map(|want| {
            let found = had.iter().enumerate().position(|(n, h)| !taken[n] && name(h) == name(want));
            if let Some(n) = found {
                taken[n] = true;
            }
            (*want, found)
        })
        .collect();
    let mut left = (0..had.len()).filter(|n| !taken[*n]);
    for pair in &mut pairs {
        if pair.1.is_none() {
            pair.1 = left.next();
        }
    }
    pairs.into_iter().map(|(want, n)| (want, n.map(|n| had[n]))).collect()
}

/// What makes the region `had` the region `want`, its id kept.
fn region_changes(had: &Region, want: &Region) -> Vec<ProjectAction> {
    let id = had.id;
    let mut changes = Vec::new();
    if had.start != want.start || had.end != want.end {
        changes.push(MarkerAction::SetRegionBounds {
            id,
            start: want.start,
            end: want.end,
        });
    }
    if had.name != want.name {
        changes.push(MarkerAction::RenameRegion {
            id,
            name: want.name.clone(),
        });
    }
    if had.color != want.color {
        changes.push(MarkerAction::SetRegionColor { id, color: want.color });
    }
    if had.lane != want.lane {
        changes.push(MarkerAction::SetRegionLane { id, lane: want.lane });
    }
    changes.into_iter().map(ProjectAction::Marker).collect()
}

/// What makes the marker `had` the marker `want`, its id kept.
fn marker_changes(had: &Marker, want: &Marker) -> Vec<ProjectAction> {
    let id = had.id;
    let mut changes = Vec::new();
    if had.at != want.at {
        changes.push(MarkerAction::MoveMarker { id, at: want.at });
    }
    if had.name != want.name {
        changes.push(MarkerAction::RenameMarker {
            id,
            name: want.name.clone(),
        });
    }
    if had.color != want.color {
        changes.push(MarkerAction::SetMarkerColor { id, color: want.color });
    }
    if had.lane != want.lane {
        changes.push(MarkerAction::SetMarkerLane { id, lane: want.lane });
    }
    changes.into_iter().map(ProjectAction::Marker).collect()
}

/// The top-level track called `name`, or one inside `parent` called so.
fn track_named(state: &ProjectState, parent: Option<TrackId>, name: &str) -> Option<TrackId> {
    state
        .tracks
        .all()
        .iter()
        .find(|t| t.parent == parent && t.name.trim().eq_ignore_ascii_case(name))
        .map(|t| t.id)
}

/// The Keyflow folder: the top-level track of that name, or the action
/// that makes it.
fn keyflow_folder(state: &ProjectState, fresh: &mut dyn FnMut() -> u64) -> (Vec<ProjectAction>, TrackId) {
    if let Some(folder) = track_named(state, None, midi::FOLDER).or_else(|| track_named(state, None, midi::OLD_FOLDER)) {
        return (Vec::new(), folder);
    }
    let folder = TrackId(fresh_id(state, fresh));
    // Twice a row: the whole chart is drawn on it, its parts on its tracks (#1139).
    let made = vec![
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(folder, midi::FOLDER),
        }),
        ProjectAction::Track(TrackAction::SetHeight {
            id: folder,
            height: Some(midi::FOLDER_HEIGHT),
        }),
    ];
    (made, folder)
}

/// A fresh id no track or item of `state` has.
fn fresh_id(state: &ProjectState, fresh: &mut dyn FnMut() -> u64) -> u64 {
    new_id(fresh, |id| {
        state.tracks.get(TrackId(id)).is_some() || state.items.get(ItemId(id)).is_some()
    })
}

/// The first id from `fresh` that isn't `taken`.
///
/// `fresh` gives a new id on every call (a counter). One that gives the
/// same id twice in a row is a bug in the caller, and would make this
/// loop forever once that id is taken, so it panics here instead.
fn new_id(fresh: &mut dyn FnMut() -> u64, taken: impl Fn(u64) -> bool) -> u64 {
    let mut last = None;
    loop {
        let id = fresh();
        assert_ne!(
            last,
            Some(id),
            "`fresh` gave id {id} twice in a row: it must give a new id on every call"
        );
        if !taken(id) {
            return id;
        }
        last = Some(id);
    }
}

/// `wanted` (its id aside) as the one item of `role` on the track called
/// `name` in `folder` (made when missing): nothing when it's there so,
/// else every item of that role there replaced by it.
fn one_item(
    state: &ProjectState,
    folder: TrackId,
    name: &str,
    role: midi_conventions::Role,
    wanted: impl FnOnce(TrackId) -> item::Item,
    fresh: &mut dyn FnMut() -> u64,
) -> Vec<ProjectAction> {
    let mut actions = Vec::new();
    let track = track_named(state, Some(folder), name).unwrap_or_else(|| {
        let track = TrackId(fresh_id(state, fresh));
        actions.push(ProjectAction::Track(TrackAction::AddTrack {
            track: Track {
                parent: Some(folder),
                ..Track::new(track, name)
            },
        }));
        track
    });
    let wanted = wanted(track);
    let mine: Vec<&item::Item> = state
        .items
        .on(track)
        .filter(|i| midi_conventions::Role::of(&i.data) == Some(role))
        .collect();
    let same = |i: &item::Item| i.position == wanted.position && i.length == wanted.length && i.data == wanted.data;
    if let [one] = mine.as_slice()
        && same(one)
    {
        return actions;
    }
    actions.extend(mine.iter().map(|i| ProjectAction::Item(ItemAction::RemoveItem { id: i.id })));
    actions.push(ProjectAction::Item(ItemAction::AddItem {
        item: item::Item {
            id: ItemId(fresh_id(state, fresh)),
            ..wanted
        },
    }));
    actions
}

/// `wanted` (their ids and track aside) as the items of `role` on the
/// track called `name` in `folder` (made when missing): nothing when
/// they're there so, else every item of that role there replaced by them.
fn some_items(
    state: &ProjectState,
    folder: TrackId,
    name: &str,
    role: midi_conventions::Role,
    wanted: Vec<item::Item>,
    fresh: &mut dyn FnMut() -> u64,
) -> Vec<ProjectAction> {
    let mut actions = Vec::new();
    let track = track_named(state, Some(folder), name).unwrap_or_else(|| {
        let track = TrackId(fresh_id(state, fresh));
        actions.push(ProjectAction::Track(TrackAction::AddTrack {
            track: Track {
                parent: Some(folder),
                ..Track::new(track, name)
            },
        }));
        track
    });
    let mine: Vec<&item::Item> = state
        .items
        .on(track)
        .filter(|i| midi_conventions::Role::of(&i.data) == Some(role))
        .collect();
    let same = mine.len() == wanted.len()
        && mine
            .iter()
            .zip(&wanted)
            .all(|(have, want)| have.position == want.position && have.length == want.length && have.data == want.data);
    if same {
        return actions;
    }
    actions.extend(mine.iter().map(|i| ProjectAction::Item(ItemAction::RemoveItem { id: i.id })));
    let mut taken: Vec<u64> = Vec::new();
    for want in wanted {
        let id = loop {
            let id = fresh_id(state, fresh);
            if !taken.contains(&id) {
                taken.push(id);
                break id;
            }
        };
        actions.push(ProjectAction::Item(ItemAction::AddItem {
            item: item::Item {
                id: ItemId(id),
                track,
                ..want
            },
        }));
    }
    actions
}

/// The chart's MIDI item on the Keyflow folder's CHORD track: the chart
/// as spelt notes and notation (`chart_midi`) on its bars as played.
fn chart_item(layout: &Layout, text: &str, state: &ProjectState, folder: TrackId, fresh: &mut dyn FnMut() -> u64) -> Vec<ProjectAction> {
    let Ok(chart) = parse_chart(text) else { return Vec::new() };
    let content = chart_midi::write(&chart, &layout.bars);
    one_item(
        state,
        folder,
        midi::CHORD_TRACK,
        midi_conventions::Role::Chart,
        |track| midi::item(&content, text, ItemId(0), track, layout.song_end),
        fresh,
    )
}

/// The whole chart drawn on its folder (#1139): an item of the folder's
/// own holding the chart's text and no notes (its Master Rhythm row),
/// across the song; its tracks hold its parts.
fn folder_view(layout: &Layout, text: &str, state: &ProjectState, folder: TrackId, fresh: &mut dyn FnMut() -> u64) -> Vec<ProjectAction> {
    let mut wanted = midi_item::MidiItem::new().item(ItemId(0), folder, 0.0, layout.song_end);
    midi_conventions::Role::ChartPart.write_into(&mut wanted.data);
    wanted
        .data
        .insert(midi_conventions::chart::SOURCE.into(), item::KindValue::Text(text.to_string()));
    let mine: Vec<&item::Item> = state
        .items
        .on(folder)
        .filter(|i| midi_conventions::Role::of(&i.data) == Some(midi_conventions::Role::ChartPart))
        .collect();
    if let [one] = mine.as_slice()
        && one.position == wanted.position
        && one.length == wanted.length
        && one.data == wanted.data
    {
        return Vec::new();
    }
    let mut actions: Vec<ProjectAction> = mine
        .iter()
        .map(|i| ProjectAction::Item(ItemAction::RemoveItem { id: i.id }))
        .collect();
    actions.push(ProjectAction::Item(ItemAction::AddItem {
        item: item::Item {
            id: ItemId(fresh_id(state, fresh)),
            ..wanted
        },
    }));
    actions
}

/// The track the lyrics are on, in the Keyflow folder (`lyrics::LYRICS_TRACK`).
pub const LYRICS_TRACK: &str = lyrics::LYRICS_TRACK;

/// The song's lines from `lrc` (a synced `.lrc`'s text), as old Studio
/// stamped them (`engine-core/src/prepare.rs:139` `stamp_lyrics`): the
/// recording's 0 at the song's start, the last line held to its end; with
/// an anchor (`lyrics::Anchor`), moved so its line starts that many beats
/// from its section's first downbeat. Gives the lines `(start, end,
/// text)`, seconds, and whether the anchor placed them (`None` without
/// one).
pub fn lyric_lines(lrc: &str, layout: &Layout) -> (Vec<(f64, f64, String)>, Option<bool>) {
    let mut lines = lyrics::Lyrics::from_lrc(lrc, layout.song_start, layout.song_end);
    let placed = lyrics::Anchor::in_lrc(lrc).map(|anchor| {
        let downbeat = layout
            .sections
            .iter()
            .filter(|s| anchor.names(&s.name))
            .map(|s| s.start)
            .reduce(f64::min);
        downbeat.is_some_and(|downbeat| {
            let at = layout
                .tempo
                .seconds_at(time::Beats(layout.tempo.beats_at(Seconds(downbeat)).0 + anchor.beats))
                .0;
            lines.align(&anchor.line, at, anchor.drop_before, layout.song_end)
        })
    });
    (lines.lines.into_iter().map(|l| (l.start, l.end, l.text)).collect(), placed)
}

/// The lyrics' MIDI item on the Keyflow folder's Lyrics track: a lyric
/// event where each line starts, a gap where one ends before the next
/// starts (`midi_conventions::lyrics`), from 0 to the song's end.
pub fn lyrics_item(
    lrc: &str,
    layout: &Layout,
    state: &ProjectState,
    folder: TrackId,
    fresh: &mut dyn FnMut() -> u64,
) -> Vec<ProjectAction> {
    let (lines, _) = lyric_lines(lrc, layout);
    let tick = |at: f64| (layout.tempo.beats_at(Seconds(at.max(0.0))).0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64;
    let mut content = midi_item::MidiItem::new();
    for (k, (start, end, text)) in lines.iter().enumerate() {
        content.events.insert(
            midi_item::EventId(content.events.len() as u64),
            midi_conventions::lyrics::line(tick(*start), text),
        );
        let next = lines.get(k + 1).map_or(layout.song_end, |l| l.0);
        if *end < next - TOUCHING {
            content.events.insert(
                midi_item::EventId(content.events.len() as u64),
                midi_conventions::lyrics::gap(tick(*end)),
            );
        }
    }
    let wanted = |track| {
        let mut item = content.item(ItemId(0), track, 0.0, layout.song_end);
        midi_conventions::Role::Lyrics.write_into(&mut item.data);
        item
    };
    one_item(state, folder, LYRICS_TRACK, midi_conventions::Role::Lyrics, wanted, fresh)
}

#[cfg(test)]
mod tests;
