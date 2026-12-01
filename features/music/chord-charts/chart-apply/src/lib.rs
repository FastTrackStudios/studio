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
//! - **The tempo map**: the opening tempo and meter, and a point on each
//!   played bar whose tempo or meter differs from the bar before. A tempo
//!   change inside a bar is that bar's average, so every barline is where
//!   the chart puts it.
//! - **Sections**: each run of played bars from one chart section is a
//!   region on the SECTIONS ruler lane, named as old Studio named a
//!   section region (`keyflow/actions.rs:927` `section_name`): its kind's
//!   abbreviation (`VS`), numbered when the kind comes back (`VS 1`,
//!   `VS 2`), lettered when it follows itself (`VS A`, `VS B`), both
//!   (`VS 1A`); a section with a name of its own (`[End]`) is named so. A
//!   count-in isn't a section: it's the `COUNT-IN` marker.
//! - **The song**: a region on the SONG lane named for the song, from 0 to
//!   the end; `COUNT-IN` at 0, `SONGSTART` after the count-in, `SONGEND`
//!   where the last bar ends, `=END` four seconds after it (old
//!   `demo.rs:421`: the ring-out), on the MARKS lane. The song's length
//!   follows `=END`.
//! - **The key**: the chart's opening key, from 0.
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

pub mod midi;

use chord_chart::sections::SectionType;
use chord_chart::{Chart, ScaleMode};
use keyflow_lang::text::bar_times::{BarClock, BarTime, DEFAULT_BPM, bar_times};
use keyflow_lang::text::chart::parse_chart;
use item::{ItemAction, ItemId};
use marker::{MarkId, Marker, MarkerAction, Marks, Region};
use track::{Track, TrackAction, TrackId};
use project::{ProjectAction, ProjectState};
use song_chart::{ChartApplied, SongChartAction};
use song_key::{Key, KeyChange, SongKeyAction};
use tempo_map::{TempoAction, TempoMap, TempoPoint, TimeSignature};

/// The ruler lane the song's region is on (old `CoreLane::Song`).
pub const SONG_LANE: u32 = 0;
/// The ruler lane its sections are on (old `CoreLane::Sections`).
pub const SECTIONS_LANE: u32 = 1;
/// The ruler lane its song markers are on (old `CoreLane::Marks`).
pub const MARKS_LANE: u32 = 2;
/// The three lanes' names, by lane number (old `CoreLane::display_name`).
pub const LANE_NAMES: [&str; 3] = ["SONG", "SECTIONS", "MARKS"];

pub const COUNT_IN: &str = "COUNT-IN";
pub const SONG_START: &str = "SONGSTART";
pub const SONG_END: &str = "SONGEND";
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
}

/// A chart laid out in time.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The chart's own title, when it gives one.
    pub title: Option<String>,
    pub tempo: TempoMap,
    pub key: Option<Key>,
    /// Where bar 1 is, seconds: the count-in's length.
    pub song_start: f64,
    /// Where the last bar ends.
    pub song_end: f64,
    pub sections: Vec<Section>,
    /// Its chords on their bars as played, in quarter notes on [`tempo`](Self::tempo).
    pub chords: Vec<midi::Voiced>,
}

impl Layout {
    /// Where the song ends, `=END`: the ring-out after the last bar.
    pub fn end(&self) -> f64 {
        self.song_end + RING_OUT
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
    Ok(Layout {
        title: chart.metadata.title.clone().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()),
        chords: midi::voiced(chart, &played, &tempo),
        tempo,
        key: chart.initial_key.as_ref().map(key_of),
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
    let layout = layout(text)?;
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
        let wanted = [KeyChange { at: 0.0, key }];
        if state.key.changes() != wanted {
            actions.extend(state.key.changes().iter().map(|change| ProjectAction::SongKey(SongKeyAction::RemoveKeyChange { at: change.at })));
            actions.push(ProjectAction::SongKey(SongKeyAction::SetKeyChange { change: wanted[0] }));
        }
    }
    actions.extend(marks(&layout, layout.title.as_deref().unwrap_or(title), &state.marks, fresh));
    actions.extend(chart_item(&layout, text, state, fresh));
    let applied = ChartApplied {
        sections: u32::try_from(layout.sections.len()).unwrap_or(u32::MAX),
        bpm: layout.tempo.bpm,
        song_start: layout.song_start,
    };
    Ok(Applied { actions, applied, layout })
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
        let meter = chart.initial_time_signature.or(chart.time_signature).map_or(TimeSignature::COMMON, |ts| meter(ts.numerator, ts.denominator));
        Opening { bpm, meter }
    }

    fn bar_seconds(self) -> f64 {
        quarters(self.meter) * 60.0 / self.bpm
    }
}

/// A meter, a missing one (0) read as 4/4 as `bar_times` reads it.
fn meter(numerator: u32, denominator: u32) -> TimeSignature {
    if numerator == 0 || denominator == 0 { TimeSignature::COMMON } else { TimeSignature::new(numerator, denominator) }
}

/// A bar of `meter` in quarter notes: what the tempo counts.
fn quarters(meter: TimeSignature) -> f64 {
    f64::from(meter.numerator) * 4.0 / f64::from(meter.denominator)
}

/// The bars of a leading `Count` section: as many as it says, else as many
/// as it writes (as `chart_reader::written` counts them).
fn count_in_bars(chart: &Chart) -> u32 {
    chart.sections.first().filter(|first| first.section.section_type.is_compact()).map_or(0, |count| {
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
        .map_or(TimeSignature::COMMON, |measure| meter(measure.time_signature.0.into(), measure.time_signature.1.into()))
}

/// A tempo to a millionth of a beat a minute: a bar's length divided back
/// into a tempo carries float dust.
fn tidy(bpm: f64) -> f64 {
    (bpm * 1e6).round() / 1e6
}

/// The opening tempo and meter, and a point on each bar whose tempo or
/// meter differs from the bar before (its meter given only where it
/// changes).
fn tempo_map(chart: &Chart, played: &[BarTime], opening: Opening) -> TempoMap {
    let (mut bpm, mut meter) = (opening.bpm, opening.meter);
    let mut points = Vec::new();
    for bar in played {
        let this_meter = bar_meter(chart, bar);
        let this_bpm = tidy(quarters(this_meter) * 60.0 / (bar.end - bar.start));
        let meter_changes = this_meter != meter;
        if meter_changes || (this_bpm - bpm).abs() > 1e-6 {
            points.push(TempoPoint {
                signature: meter_changes.then_some(this_meter),
                ..TempoPoint::new(bar.start, this_bpm)
            });
        }
        (bpm, meter) = (this_bpm, this_meter);
    }
    TempoMap::from_points(opening.bpm, opening.meter, points)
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
                let kind = chart.sections.get(bar.section).map_or(SectionType::Custom(String::new()), |s| s.section.section_type.clone());
                runs.push((bar.section, Run { kind, start: bar.start, end: bar.end, bars: 1 }));
            }
        }
    }
    let runs: Vec<Run> = runs.into_iter().map(|(_, run)| run).collect();
    let names = names(&runs);
    runs.into_iter().zip(names).map(|(run, name)| Section { name, start: run.start, end: run.end, bars: run.bars }).collect()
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
    [COUNT_IN, SONG_START, SONG_END, END].iter().any(|m| name.trim().eq_ignore_ascii_case(m))
}

/// Whether `region` is on a lane the chart lays: the song's (the first,
/// which a region with no lane is on) or the sections'.
fn is_laid_region(region: &Region) -> bool {
    matches!(region.lane, None | Some(SONG_LANE) | Some(SECTIONS_LANE))
}

/// A region or marker as laid, its id aside.
type Mark = (String, f64, f64, Option<u32>);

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
        ..Region::new(MarkId(0), section.start, section.end, section.name.clone())
    }));
    let markers: Vec<Marker> = [(COUNT_IN, 0.0), (SONG_START, layout.song_start), (SONG_END, layout.song_end), (END, layout.end())]
        .into_iter()
        .map(|(name, at)| Marker {
            lane: Some(MARKS_LANE),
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
    let had = shape(&mut had_regions.iter().map(|r| (r.name.clone(), r.start, r.end, r.lane)).chain(had_markers.iter().map(|m| (m.name.clone(), m.at, m.at, m.lane))));
    let wanted = shape(&mut regions.iter().map(|r| (r.name.clone(), r.start, r.end, r.lane)).chain(markers.iter().map(|m| (m.name.clone(), m.at, m.at, m.lane))));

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
    actions.extend(had_regions.iter().map(|r| ProjectAction::Marker(MarkerAction::RemoveRegion { id: r.id })));
    actions.extend(had_markers.iter().map(|m| ProjectAction::Marker(MarkerAction::RemoveMarker { id: m.id })));
    let used = |id: u64| marks.regions().iter().any(|r| r.id.0 == id) || marks.markers().iter().any(|m| m.id.0 == id);
    let mut id = || loop {
        let id = fresh();
        if !used(id) {
            return MarkId(id);
        }
    };
    for region in regions {
        actions.push(ProjectAction::Marker(MarkerAction::AddRegion { region: Region { id: id(), ..region } }));
    }
    for marker in markers {
        actions.push(ProjectAction::Marker(MarkerAction::AddMarker { marker: Marker { id: id(), ..marker } }));
    }
    actions
}

/// The top-level track called `name`, or one inside `parent` called so.
fn track_named(state: &ProjectState, parent: Option<TrackId>, name: &str) -> Option<TrackId> {
    state.tracks.all().iter().find(|t| t.parent == parent && t.name.trim().eq_ignore_ascii_case(name)).map(|t| t.id)
}

/// The chart's MIDI item on the Keyflow folder's CHORD track (both made
/// when missing): nothing when it's there as it should be, else every
/// chart item there replaced by it.
fn chart_item(layout: &Layout, text: &str, state: &ProjectState, fresh: &mut dyn FnMut() -> u64) -> Vec<ProjectAction> {
    let used = |id: u64| state.tracks.get(TrackId(id)).is_some() || state.items.get(ItemId(id)).is_some();
    let mut id = || loop {
        let id = fresh();
        if !used(id) {
            return id;
        }
    };
    let mut actions = Vec::new();
    let folder = track_named(state, None, midi::FOLDER).unwrap_or_else(|| {
        let folder = TrackId(id());
        actions.push(ProjectAction::Track(TrackAction::AddTrack { track: Track::new(folder, midi::FOLDER) }));
        folder
    });
    let chord = track_named(state, Some(folder), midi::CHORD_TRACK).unwrap_or_else(|| {
        let chord = TrackId(id());
        actions.push(ProjectAction::Track(TrackAction::AddTrack {
            track: Track { parent: Some(folder), ..Track::new(chord, midi::CHORD_TRACK) },
        }));
        chord
    });
    let keys: Vec<(f64, song_key::Key)> = layout.key.map(|key| (0.0, key)).into_iter().collect();
    let content = midi::content(&layout.chords, &layout.sections, &keys, &layout.tempo);
    let wanted = midi::item(&content, text, ItemId(0), chord, layout.song_end);
    let mine: Vec<&item::Item> = state.items.on(chord).filter(|i| midi_conventions::Role::of(&i.data) == Some(midi_conventions::Role::Chart)).collect();
    let same = |i: &item::Item| i.position == wanted.position && i.length == wanted.length && i.data == wanted.data;
    if let [one] = mine.as_slice()
        && same(one)
    {
        return actions;
    }
    actions.extend(mine.iter().map(|i| ProjectAction::Item(ItemAction::RemoveItem { id: i.id })));
    actions.push(ProjectAction::Item(ItemAction::AddItem { item: item::Item { id: ItemId(id()), ..wanted } }));
    actions
}
