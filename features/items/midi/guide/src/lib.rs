//! The guide generated: a song's sections and tempo map in, its click, its
//! spoken count and its spoken section cues out, as MIDI items written as
//! `midi-conventions` says (a `role` of click, count or guide; old Studio's
//! note layout). A pure function: regenerating the same song gives the same
//! items.
//!
//! Old Studio's guide, at `6985ad98f`, existed three times:
//! `engine-domain/src/guide/` (the authoring half, `guide/mod.rs`, and the
//! engine that plays, `guide/engine/`), `keyflow-lang/src/midi/guide/` (a
//! chart-side copy of the legacy plug-in's scheduler) and
//! `plugins/guide` (a CLAP/VST3 shell around engine-domain's engine).
//! The one that ran when a session opened was engine-domain's: prepare
//! (`engine-core/src/prepare.rs:850`) called its `Guide::generate`, which
//! wrote the notes this crate writes, played by `engine-runtime`'s
//! `guide_instrument.rs` (engine-domain's `GuideEngine` in MIDI mode). Its
//! rules are the ones ported here:
//!
//! - **The click** ([`click_notes`], `guide/engine/midi.rs:233`): a note on
//!   every beat of each tempo segment, a beat being the meter's own unit (an
//!   eighth in 6/8, so six a bar), the bar's first accented; below 75 bpm
//!   eighths between the beats too. Through tempo changes and ramps the
//!   beats are the tempo map's ([`click_through`]); the bar count starts
//!   again at a meter change only (the old click held a ramp at its first
//!   tempo and started the bar again at every tempo point: off the song).
//! - **The count** ([`schedule`], `guide/engine/schedule.rs:291`): one bar
//!   counted into every section whose spoken name differs from the one
//!   before ("1 2 3 4" ending on its downbeat), unless it would start before
//!   0; into the first section from a count-in marker over the measures to
//!   it, only the last of them counted; and two bars counted out before the
//!   song's end ("1 _ 2 _ | 1 2 3 4").
//! - **The cues**: each new section announced a bar before it starts (on
//!   the count's "1", never before the count-in marker or 0), and "Ending"
//!   where the count-out starts. A count the cue lands on is kept, at
//!   velocity 1: the instrument plays the cue in its place
//!   (`guide/engine/midi.rs:136` `mark_counts_under_cues`).

pub mod count_in;
pub mod sections;

use item::{Item, ItemId, KindData, KindValue};
use midi_conventions::{Cue, Role, click, count, trigger_length};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use player_click::Every;
use tempo_map::{TempoMap, TempoShape};
use time::{Beats, Seconds};
use track::TrackId;

pub use sections::{Section, Song, parse_name, song_of};

/// The item data field that holds how finely a click item goes (`Every`'s
/// word). A click without one is automatic.
pub const EVERY: &str = "every";

/// How finely the click written with this item data goes.
pub fn every_of(data: &KindData) -> Every {
    match data.get(EVERY) {
        Some(KindValue::Text(name)) => Every::named(name).unwrap_or_default(),
        Some(KindValue::Flag(_) | KindValue::Number(_)) | None => Every::Auto,
    }
}

/// Notes a beat at `bpm`, and the note off the beat: automatic is eighths
/// below [`click::EIGHTHS_BELOW_BPM`] and the beat at or above it, decided
/// per tempo segment (`midi.rs:186` `ClickSubdivision`).
fn divisions(every: Every, bpm: f64) -> (u32, u8) {
    match every {
        Every::Auto if bpm < click::EIGHTHS_BELOW_BPM => (2, click::EIGHTH),
        Every::Auto | Every::Beat => (1, click::BEAT),
        Every::Eighth => (2, click::EIGHTH),
        Every::Sixteenth => (4, click::SIXTEENTH),
        Every::Triplet => (3, click::TRIPLET),
    }
}

/// What the guide has, and how it counts (old Studio's defaults:
/// `schedule.rs:236`, `:264`, with the generator's `guide_replace_beat1`
/// off, `guide/mod.rs:217`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    pub click: bool,
    pub count: bool,
    pub cues: bool,
    /// How finely the click goes.
    pub every: Every,
    /// A bar counted into every new section.
    pub count_into_sections: bool,
    /// Of a count-in over several bars, only the last counted.
    pub count_final_measure_only: bool,
    /// Two bars counted out before the song's end, and "Ending".
    pub count_out: bool,
    /// How many bars before a section it's announced.
    pub speak_lead_measures: f64,
    /// The legacy count options: over 16, end the count on 1 a measure
    /// early; in odd meters, count the groups before the last.
    pub offset_count_by_one: bool,
    pub full_count_odd_time: bool,
    /// `None` (the default, and what every project gets): every note on
    /// channel 0, played on its own frame. `Some`: old Studio's fault
    /// reproduced, for comparing with its reference renders only, never in
    /// a project: a note its renderer played a frame before its own goes on
    /// [`midi_conventions::EARLY_CHANNEL`] ([`old_frame`]).
    pub old_placement: Option<OldPlacement>,
}

/// How old Studio's renderer placed an event: at this rate, in blocks this
/// long from frame 0 (its offline render's: 48 kHz, 1,024 frames). Its
/// fault, reproduced only to compare with its reference renders; never
/// used in a project. It put an event at the floor of
/// `(time − block start) × rate` (`daw-standalone/src/audio_engine/render/
/// midi.rs:50` at `6985ad98f`), and float error in the time and in the
/// block's start left some a hair under their frame: a frame early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OldPlacement {
    pub rate: u32,
    pub block: u32,
}

impl OldPlacement {
    pub const REFERENCES: OldPlacement = OldPlacement {
        rate: 48_000,
        block: 1_024,
    };
}

impl Default for Options {
    fn default() -> Options {
        Options {
            click: true,
            count: true,
            cues: true,
            every: Every::Auto,
            count_into_sections: true,
            count_final_measure_only: true,
            count_out: true,
            speak_lead_measures: 1.0,
            offset_count_by_one: true,
            full_count_odd_time: true,
            old_placement: None,
        }
    }
}

/// One note of the guide, where it plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuideNote {
    pub role: Role,
    /// Seconds.
    pub at: f64,
    pub pitch: u8,
    pub velocity: u8,
}

/// A stretch of one tempo and meter (`midi.rs:154` `TempoSegment`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub bpm: f64,
    pub num: u32,
    pub den: u32,
}

impl Segment {
    /// A beat in the meter's own unit, seconds.
    fn beat(&self) -> f64 {
        60.0 / self.bpm * 4.0 / f64::from(self.den.max(1))
    }
}

/// The tempo map from `start` to `end` as segments: each tempo point a
/// segment, from where it is (or `start`), with the meter there; one at
/// `start` when no point is (`guide/mod.rs:458` `tempo_segments`). A ramp
/// is held at its point's tempo, as the old click held it.
pub fn segments(tempo: &TempoMap, start: f64, end: f64) -> Vec<Segment> {
    let segment = |at: f64, bpm: f64| {
        let signature = tempo.signature_at(Seconds(at));
        Segment {
            start: at,
            bpm,
            num: signature.numerator.max(1),
            den: signature.denominator.max(1),
        }
    };
    let mut out: Vec<Segment> = tempo
        .points()
        .iter()
        .filter(|p| p.at < end)
        .map(|p| segment(p.at.max(start), p.bpm))
        .collect();
    if out.first().map(|s| s.start) != Some(start) {
        out.insert(0, segment(start, tempo.tempo_at(Seconds(start))));
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Of the points before `start`, the last is the tempo there.
    let last = out.iter().rposition(|s| s.start <= start).unwrap_or(0);
    out.drain(..last);
    out
}

/// Whether the tempo or the meter moves between `start` and `end`.
fn changes(tempo: &TempoMap, start: f64, end: f64) -> bool {
    let points = tempo.points();
    let ramps = points
        .windows(2)
        .any(|pair| pair[0].shape != TempoShape::Hold && pair[0].bpm != pair[1].bpm && pair[0].at < end && pair[1].at > start);
    ramps || segments(tempo, start, end).len() > 1
}

/// The click over `start..end` on a tempo that changes there: every beat
/// where `tempo` puts it, the bars counted on from `start` and again from
/// each meter change.
pub fn click_through(tempo: &TempoMap, start: f64, end: f64, every: Every) -> Vec<GuideNote> {
    let mut bars: Vec<f64> = tempo
        .points()
        .iter()
        .filter(|point| point.signature.is_some() && point.at > start && point.at < end)
        .map(|point| point.at)
        .collect();
    bars.insert(0, start);
    bars.dedup();
    let mut notes = Vec::new();
    for (i, from) in bars.iter().copied().enumerate() {
        let until = bars.get(i + 1).copied().unwrap_or(end);
        let signature = tempo.signature_at(Seconds(from));
        let (num, beat) = (u64::from(signature.numerator.max(1)), 4.0 / f64::from(signature.denominator.max(1)));
        let origin = tempo.beats_at(Seconds(from)).0;
        for index in 0u64.. {
            let time = |part: f64| tempo.seconds_at(Beats(beat.mul_add(index as f64 + part, origin))).0;
            let at = time(0.0);
            // The nanosecond's grace of [`click_notes`].
            if at >= until - 1e-9 {
                break;
            }
            let downbeat = index % num == 0;
            notes.push(GuideNote {
                role: Role::Click,
                at,
                pitch: if downbeat { click::ACCENT } else { click::BEAT },
                velocity: if downbeat { click::ACCENT_VELOCITY } else { click::VELOCITY },
            });
            let (per_beat, off) = divisions(every, tempo.tempo_at(Seconds(at)));
            notes.extend(
                (1..per_beat)
                    .map(|part| time(f64::from(part) / f64::from(per_beat)))
                    .take_while(|at| *at < until - 1e-9)
                    .map(|at| GuideNote {
                        role: Role::Click,
                        at,
                        pitch: off,
                        velocity: click::VELOCITY,
                    }),
            );
        }
    }
    notes
}

/// The most clicks [`click_notes`] writes (seven hours of eighths at 120):
/// a song's end put hours too far mustn't fill the memory.
pub const MOST_CLICKS: usize = 100_000;

/// The click over `[start of the first segment, end)` (`midi.rs:233`), as
/// far as [`MOST_CLICKS`].
pub fn click_notes(segments: &[Segment], end: f64, every: Every) -> Vec<GuideNote> {
    let mut notes = Vec::new();
    for (i, segment) in segments.iter().enumerate() {
        let (per_beat, off) = divisions(every, segment.bpm);
        let until = segments.get(i + 1).map_or(end, |next| next.start).min(end);
        let beat = segment.beat();
        if until <= segment.start || beat <= 0.0 {
            continue;
        }
        let step = beat / f64::from(per_beat);
        for index in 0u64.. {
            let at = step.mul_add(index as f64, segment.start);
            // A nanosecond's grace: a beat that lands on the segment's end
            // by float error is the next segment's (the old loop could
            // stamp one on the song's end).
            if at >= until - 1e-9 || notes.len() >= MOST_CLICKS {
                break;
            }
            let on_beat = index % u64::from(per_beat) == 0;
            let downbeat = on_beat && (index / u64::from(per_beat)) % u64::from(segment.num) == 0;
            notes.push(GuideNote {
                role: Role::Click,
                at,
                pitch: if downbeat {
                    click::ACCENT
                } else if on_beat {
                    click::BEAT
                } else {
                    off
                },
                velocity: if downbeat { click::ACCENT_VELOCITY } else { click::VELOCITY },
            });
        }
    }
    notes
}

/// A count or a cue, scheduled.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Spoken {
    /// Says 1 to 8.
    Count(u8),
    Cue(Option<Cue>),
}

/// The tempo and meter the cues round one place are worked out at. A song at
/// one tempo: that one, its float arithmetic as old Studio's
/// (`schedule.rs:122` `GuideSongTiming`). Else the tempo map's, with the
/// meter of the bar before the place: the one counted.
#[derive(Debug, Clone, Copy)]
struct Timing<'a> {
    bpm: f64,
    num: i32,
    den: i32,
    /// The map, when the tempo or meter changes within the song.
    map: Option<&'a TempoMap>,
}

impl<'a> Timing<'a> {
    fn of(song: &Song, tempo: &'a TempoMap) -> Timing<'a> {
        Timing {
            map: changes(tempo, song.start, song.end).then_some(tempo),
            ..Timing::at(tempo, song.start)
        }
    }

    fn at(tempo: &TempoMap, at: f64) -> Timing<'_> {
        let signature = tempo.signature_at(Seconds(at));
        Timing {
            bpm: tempo.tempo_at(Seconds(at)),
            num: signature.numerator.max(1) as i32,
            den: signature.denominator.max(1) as i32,
            map: Some(tempo),
        }
    }

    /// For what's counted and said into `place`. Into the song's own start:
    /// at the tempo it starts at, whatever comes before it on the timeline.
    fn into(self, song: &Song, place: f64) -> Timing<'a> {
        match self.map {
            Some(tempo) if place > song.start + 1e-6 => Timing::at(tempo, place - 1e-6),
            _ => Timing { map: None, ..self },
        }
    }

    fn beat(&self) -> f64 {
        60.0 / self.bpm * 4.0 / f64::from(self.den)
    }

    /// How long the `bars` bars up to `place` are, seconds (past 0, at the
    /// tempo here).
    fn before(&self, place: f64, bars: f64) -> f64 {
        let Some(tempo) = self.map else {
            return bars * (self.beat() * f64::from(self.num));
        };
        let start = tempo.beats_at(Seconds(place)).0 - bars * self.measure_quarters();
        if start < 0.0 {
            place - start * 60.0 / self.bpm
        } else {
            place - tempo.seconds_at(Beats(start)).0
        }
    }

    /// Where the beat `beats` after `start` is, seconds.
    fn after(&self, start: f64, beats: f64) -> f64 {
        let Some(tempo) = self.map.filter(|_| start >= 0.0) else {
            return beats.mul_add(self.beat(), start);
        };
        let quarters = beats * 4.0 / f64::from(self.den);
        tempo.seconds_at(Beats(tempo.beats_at(Seconds(start)).0 + quarters)).0
    }

    fn quarters(&self, seconds: f64) -> f64 {
        self.map
            .map_or(seconds * self.bpm / 60.0, |tempo| tempo.beats_at(Seconds(seconds)).0)
    }

    fn measure_quarters(&self) -> f64 {
        f64::from(self.num) * 4.0 / f64::from(self.den)
    }
}

/// The counts of a count-in `total` bars long from `start` (`schedule.rs:499`
/// `push_count_pattern`).
fn count_pattern(out: &mut Vec<(f64, Spoken)>, start: f64, total: i32, timing: &Timing<'_>, options: &Options, final_only: bool) {
    let first = if final_only { total - 1 } else { 0 };
    for measure in first..total {
        let (pattern_measure, pattern_total) = if final_only { (0, 1) } else { (measure, total) };
        for beat in 1..=timing.num {
            let Some(number) = count_in::should_count(
                pattern_measure,
                beat,
                pattern_total,
                timing.num,
                timing.den,
                options.offset_count_by_one,
                options.full_count_odd_time,
            ) else {
                continue;
            };
            let Ok(number @ 1..=8) = u8::try_from(number) else { continue };
            let at = timing.after(start, f64::from(measure).mul_add(f64::from(timing.num), f64::from(beat - 1)));
            if at >= 0.0 {
                out.push((at, Spoken::Count(number)));
            }
        }
    }
}

/// Every count and cue of `song`, in time order (`schedule.rs:291`
/// `CueSchedule::build`).
fn schedule(song: &Song, song_timing: Timing<'_>, options: &Options) -> Vec<(f64, Spoken)> {
    let mut out = Vec::new();
    let first_musical = song
        .sections
        .iter()
        .position(|s| s.kind != chord_chart::sections::SectionType::CountIn);
    let mut previous: Option<String> = None;
    for (i, section) in song.sections.iter().enumerate() {
        let name = section.spoken_name();
        let change = previous.as_deref() != Some(name.as_str());
        let timing = &song_timing.into(song, section.start);
        let count_in = song.count_in.filter(|_| Some(i) == first_musical);
        // The count into it.
        if let Some(from) = count_in {
            let total = count_in::measures(timing.quarters(from), timing.quarters(section.start), timing.measure_quarters());
            let start = section.start - timing.before(section.start, f64::from(total));
            count_pattern(&mut out, start, total, timing, options, options.count_final_measure_only);
        } else if change && options.count_into_sections && section.start - timing.before(section.start, 1.0) >= 0.0 {
            count_pattern(
                &mut out,
                section.start - timing.before(section.start, 1.0),
                1,
                timing,
                options,
                true,
            );
        }
        // Its cue.
        if change {
            let mut lead = timing.before(section.start, options.speak_lead_measures);
            if let Some(from) = count_in {
                lead = lead.min(section.start - from);
            }
            out.push(((section.start - lead).max(0.0), Spoken::Cue(section.cue())));
        }
        previous = Some(name);
        // The count out, after the last section (`schedule.rs:461`).
        if options.count_out && i + 1 == song.sections.len() {
            let timing = &song_timing.into(song, song.end);
            let start = song.end - timing.before(song.end, 2.0);
            count_pattern(&mut out, start, 2, timing, options, false);
            out.push((start.max(0.0), Spoken::Cue(Some(Cue::Ending))));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Every note of the guide for `song` on `tempo`, in time order; the counts
/// a cue lands on (within a millisecond) at [`count::UNDER_CUE_VELOCITY`].
pub fn notes(song: &Song, tempo: &TempoMap, options: &Options) -> Vec<GuideNote> {
    let mut notes = Vec::new();
    if options.click {
        notes.extend(match changes(tempo, song.start, song.end) {
            true => click_through(tempo, song.start, song.end, options.every),
            false => click_notes(&segments(tempo, song.start, song.end), song.end, options.every),
        });
    }
    if options.count || options.cues {
        for (at, spoken) in schedule(song, Timing::of(song, tempo), options) {
            match spoken {
                Spoken::Count(n) if options.count => notes.push(GuideNote {
                    role: Role::Count,
                    at,
                    pitch: count::note(n).expect("1 to 8"),
                    velocity: count::VELOCITY,
                }),
                Spoken::Cue(Some(cue)) if options.cues => notes.push(GuideNote {
                    role: Role::Guide,
                    at,
                    pitch: cue.note(),
                    velocity: Cue::VELOCITY,
                }),
                Spoken::Count(_) | Spoken::Cue(_) => {}
            }
        }
        let cues: Vec<f64> = notes.iter().filter(|n| n.role == Role::Guide).map(|n| n.at).collect();
        for note in notes.iter_mut().filter(|n| n.role == Role::Count) {
            if cues.iter().any(|at| (at - note.at).abs() < 0.001) {
                note.velocity = count::UNDER_CUE_VELOCITY;
            }
        }
    }
    // The same note twice at one moment (a count into the last section and
    // the count out over the same bar) is one: old Studio stamped both, and
    // its instrument started the one sound twice on the same frame.
    let rank = |role: Role| [Role::Click, Role::Count, Role::Guide].iter().position(|r| *r == role);
    notes.sort_by(|a, b| {
        rank(a.role)
            .cmp(&rank(b.role))
            .then(a.pitch.cmp(&b.pitch))
            .then(a.at.total_cmp(&b.at))
    });
    notes.dedup_by(|b, a| a.role == b.role && a.pitch == b.pitch && (a.at - b.at).abs() < 1e-6);
    notes.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.pitch.cmp(&b.pitch)));
    notes
}

/// Old Studio's tempo map as its renderer built it from the project's
/// (`daw-standalone/src/audio_engine/render/snapshot.rs:417`): a segment per
/// tempo point (seconds, the beat there, bpm), a first one at 0.
fn old_segments(tempo: &TempoMap) -> Vec<(f64, f64, f64)> {
    let mut points: Vec<(f64, f64)> = tempo.points().iter().map(|p| (p.at, p.bpm.max(1.0))).collect();
    points.dedup_by(|later, kept| {
        let same = (later.0 - kept.0).abs() < 1e-9;
        if same {
            *kept = *later;
        }
        same
    });
    let mut segments: Vec<(f64, f64, f64)> = Vec::new();
    // Old Studio seeded 0 with the first point's tempo; its projects always
    // had a point at 0 (the file's TEMPO). This map's tempo before its first
    // point is its own opening tempo.
    if points.first().is_none_or(|p| p.0 > 1e-9) {
        segments.push((0.0, 0.0, tempo.bpm.max(1.0)));
    }
    for (at, bpm) in points {
        let beat = segments.last().map_or(0.0, |(s, b, prev)| b + (at - s) * prev / 60.0);
        segments.push((at, beat, bpm));
    }
    segments
}

/// The frame old Studio's renderer played a guide note at `seconds` (as its
/// generator worked the time out) on: the time to the project's quarter
/// notes at its one tempo (`position_conversion.rs:71`), less the item's
/// start, back to seconds through its tempo map (`snapshot.rs:681`, `:510`),
/// then the floor of its distance into the block holding it, times the
/// rate (`render/midi.rs:50`).
pub fn old_frame(seconds: f64, item_start: f64, tempo: &TempoMap, placement: OldPlacement) -> i64 {
    let bpm = tempo.bpm.max(1.0);
    let ppq = seconds * bpm / 60.0 - item_start * bpm / 60.0;
    let segments = old_segments(tempo);
    let segment = |pick: &dyn Fn(&(f64, f64, f64)) -> bool| *segments.iter().rev().find(|s| pick(s)).unwrap_or(&segments[0]);
    let (s, b, bpm) = segment(&|s| s.0 <= item_start);
    let start_beat = b + (item_start - s) * bpm / 60.0;
    let beat = start_beat + ppq;
    let (s, b, bpm) = segment(&|s| s.1 <= beat);
    let time = s + (beat - b) * 60.0 / bpm;
    let rate = f64::from(placement.rate);
    let block = i64::from(placement.block.max(1));
    let mut start = ((time * rate).floor() as i64).div_euclid(block) * block;
    while start as f64 / rate > time {
        start -= block;
    }
    while (start + block) as f64 / rate <= time {
        start += block;
    }
    start + (((time - start as f64 / rate) * rate).floor() as i64).clamp(0, block - 1)
}

/// One of the guide's MIDI items: its role, where it is and its content.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub role: Role,
    /// Seconds.
    pub start: f64,
    pub end: f64,
    /// How finely it goes, if it's the click.
    pub every: Every,
    pub content: MidiItem,
}

impl Written {
    /// The item, on `track`, its role in its data.
    pub fn item(&self, id: ItemId, track: TrackId) -> Item {
        let mut item = self.content.item(id, track, self.start, self.end - self.start);
        self.role.write_into(&mut item.data);
        if self.every != Every::Auto {
            item.data.insert(EVERY.into(), KindValue::Text(self.every.name().into()));
        }
        item
    }
}

/// The guide's items: one per role that has notes, from the song's start
/// (or its first note, if a count comes before it) to its end, each note a
/// trigger ([`trigger_length`]) at its tick in the project's beats.
pub fn items(song: &Song, tempo: &TempoMap, options: &Options) -> Vec<Written> {
    let notes = notes(song, tempo, options);
    let beats = |at: f64| tempo.beats_at(Seconds(at)).0;
    [Role::Click, Role::Count, Role::Guide]
        .into_iter()
        .filter_map(|role| {
            let mine: Vec<&GuideNote> = notes.iter().filter(|n| n.role == role).collect();
            let start = mine.first()?.at.min(song.start);
            let origin = beats(start);
            let ticks: Vec<i64> = mine
                .iter()
                .map(|n| ((beats(n.at) - origin) * TICKS_PER_QUARTER as f64).round() as i64)
                .collect();
            let mut content = MidiItem::new();
            for (k, (note, tick)) in mine.iter().zip(&ticks).enumerate() {
                let length = trigger_length(*tick, ticks.get(k + 1).copied());
                // Where the engine plays the tick (the nearest frame), and
                // whether old Studio played it a frame before.
                let early = options.old_placement.is_some_and(|placement| {
                    let at = tempo.seconds_at(time::Beats(origin + *tick as f64 / TICKS_PER_QUARTER as f64)).0;
                    let own = (at * f64::from(placement.rate)).round() as i64;
                    old_frame(note.at, start, tempo, placement) == own - 1
                });
                let channel = if early { midi_conventions::EARLY_CHANNEL } else { 0 };
                content.notes.insert(
                    NoteId(k as u64 + 1),
                    Note {
                        channel,
                        ..Note::new(*tick, length, note.pitch, note.velocity)
                    },
                );
            }
            Some(Written {
                role,
                start,
                end: song.end.max(start),
                every: if role == Role::Click { options.every } else { Every::Auto },
                content,
            })
        })
        .collect()
}

/// The click alone over `start..end`, seconds, going `every`; none where
/// there's no room for one.
pub fn click_over(start: f64, end: f64, tempo: &TempoMap, every: Every) -> Option<Written> {
    let song = Song {
        sections: Vec::new(),
        start,
        end,
        count_in: None,
    };
    let options = Options {
        count: false,
        cues: false,
        every,
        ..Options::default()
    };
    items(&song, tempo, &options).pop()
}

#[cfg(test)]
mod tests;
