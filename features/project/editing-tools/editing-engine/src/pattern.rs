//! The section's own groove as lines to quantize to
//! ([`editing::Target::Pattern`]): each section's slots, learned from its
//! events as recorded (`quantize-dsp`'s `groove`), and the line of every
//! event in one.
//!
//! **Which stretches**: the song's sections; in a song with none, runs of
//! [`RUN`] bars. **Which events**: those in no zone; a fill is where the
//! player leaves the groove, and a grid zone says its own lines.
//!
//! **Which slot**: the one the event is played in, as the groove tells;
//! or, for an event in none, the slot of its class left out in that very
//! cycle, when it is within [`DRIFTED`] of where that slot is played. A
//! tight section's slots reach only a little way, and its one late kick is
//! still that kick.
//!
//! The learner ([`Performance`]) is also the groove read's
//! ([`written::groove`]).

use std::collections::BTreeMap;

use editing::{ClassLabel, EditGroup, Event, EventId, Song};
use quantize_dsp::groove::{Groove, Hit, Slot};
use tempo_map::BarPosition;
use time::{Beats, Seconds};

use crate::{cut::Base, written};

/// How many bars are learned together in a song with no sections.
const RUN: i32 = 8;
/// How far an event may be from where a slot its cycle left out is
/// usually played and still be it, beats: two thirds of a sixteenth. Past
/// that it is more likely the next sixteenth, played on purpose.
const DRIFTED: f64 = 1.0 / 6.0;

/// Where `bar` starts, beats from the song's start.
fn bar_start(song: &Song, bar: i32) -> f64 {
    let start = BarPosition {
        bar,
        beat: 1,
        fraction: 0.0,
    };
    song.tempo.beats_at_bar(start).0
}

/// A class played at `t`, in its bar.
fn hit(song: &Song, class: usize, t: f64) -> Hit {
    let bar = song.tempo.bar_at(Seconds(t)).bar;
    Hit {
        class,
        bar,
        beat: song.tempo.beats_at(Seconds(t)).0 - bar_start(song, bar),
    }
}

/// One event, and where it is played.
struct Played<'g> {
    event: &'g Event,
    at: f64,
    hit: Hit,
}

/// What grooves are learned from: the group's events outside every zone,
/// and the written part's notes.
pub(crate) struct Performance<'g> {
    /// The classes a hit's number counts.
    pub(crate) classes: Vec<ClassLabel>,
    played: Vec<Played<'g>>,
    /// Each written note's time, and the note as a hit of its class.
    written: Vec<(f64, Hit)>,
}

impl<'g> Performance<'g> {
    /// The events where they play now, or as recorded.
    pub(crate) fn of(song: &Song, group: &'g EditGroup, base: Base) -> Self {
        let playing = written::playing(song, group);
        let notes = written::find_track(song, group)
            .map(|track| written::notes(song, track))
            .unwrap_or_default();
        let map = written::Map::of(group, &notes, &playing);
        let by_class = match base {
            Base::Now => playing,
            Base::Recorded => recorded(group),
        };
        let classes: Vec<ClassLabel> = by_class.keys().cloned().collect();
        let played = by_class
            .values()
            .enumerate()
            .flat_map(|(class, list)| list.iter().map(move |(at, event)| (class, *at, *event)))
            .filter(|(_, _, event)| !written::in_zone(group, event.at, None))
            .map(|(class, at, event)| Played {
                event,
                at,
                hit: hit(song, class, at),
            })
            .collect();
        let written = notes
            .iter()
            .filter_map(|note| {
                let label = map.0.get(&note.pitch)?;
                let class = classes.iter().position(|c| c == label)?;
                Some((note.time, hit(song, class, note.time)))
            })
            .collect();
        Self { classes, played, written }
    }

    /// The groove of the bars `from` to `to`, from the events in `within`,
    /// its lines settled by the written part. None with too few bars.
    pub(crate) fn learn(&self, song: &Song, (from, to): (f64, f64), within: (f64, f64), triplets: bool) -> Option<Learned<'_>> {
        if to <= from {
            return None;
        }
        let first_bar = song.tempo.bar_at(Seconds(from + 1e-6)).bar;
        let last_bar = song.tempo.bar_at(Seconds(to - 1e-6)).bar;
        let bars = u32::try_from(last_bar - first_bar + 1).ok()?;
        let beats = (bar_start(song, first_bar + 1) - bar_start(song, first_bar)).max(1.0);
        let played: Vec<&Played<'_>> = self.played.iter().filter(|p| p.at >= within.0 && p.at < within.1).collect();
        let hits: Vec<Hit> = played.iter().map(|p| p.hit).collect();
        let mut groove = Groove::learn_on(&hits, beats, (first_bar, bars), triplets)?;
        let written: Vec<Hit> = self
            .written
            .iter()
            .filter(|(t, _)| *t >= from - 1.0 && *t < to + 1.0)
            .map(|(_, note)| *note)
            .collect();
        groove.settle_lines(&hits, &written, written::VOTE_WINDOW_BEATS);
        Some(Learned { groove, hits, played })
    }
}

/// Each class's events as recorded, by time.
fn recorded(group: &EditGroup) -> BTreeMap<ClassLabel, Vec<(f64, &Event)>> {
    let mut out: BTreeMap<ClassLabel, Vec<(f64, &Event)>> = BTreeMap::new();
    for event in &group.events {
        out.entry(event.class.clone()).or_default().push((event.at, event));
    }
    for list in out.values_mut() {
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    out
}

/// A stretch's groove, and the hits it was learned from.
pub(crate) struct Learned<'a> {
    pub(crate) groove: Groove,
    pub(crate) hits: Vec<Hit>,
    /// The event of each hit.
    played: Vec<&'a Played<'a>>,
}

impl Learned<'_> {
    /// How far `hit` is from where `slot` is usually played, beats (late
    /// positive), round the cycle.
    fn off(&self, hit: Hit, slot: &Slot) -> f64 {
        let bar = (hit.bar - self.groove.first_bar).rem_euclid(self.groove.cycle_bars.max(1));
        let at = f64::from(bar) * self.groove.beats + hit.beat;
        let cycle = f64::from(self.groove.cycle_bars.max(1)) * self.groove.beats;
        let off = at - (slot.line + slot.feel);
        off - (off / cycle).round() * cycle
    }

    /// The hits in no slot that are one their cycle left out, each with
    /// how far it moves to that slot's line, beats. A hit is one slot's
    /// and a slot one hit's, the nearest first.
    fn drifted(&self) -> Vec<(Hit, f64)> {
        let mut out = Vec::new();
        for (_, extra, missing) in self.groove.departures(&self.hits) {
            let mut pairs: Vec<(f64, Hit, Slot)> = Vec::new();
            for hit in &extra {
                for slot in missing.iter().filter(|s| s.class == hit.class) {
                    let off = self.off(*hit, slot);
                    if off.abs() <= DRIFTED {
                        pairs.push((off, *hit, *slot));
                    }
                }
            }
            pairs.sort_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
            while let Some(&(off, hit, slot)) = pairs.first() {
                out.push((hit, -(off + slot.feel)));
                pairs.retain(|(_, h, s)| *h != hit && *s != slot);
            }
        }
        out
    }

    /// The line of every event in a slot, s.
    fn lines(&self, song: &Song) -> Vec<(EventId, f64)> {
        let drifted = self.drifted();
        let late = |hit: &Hit| drifted.iter().find(|(h, _)| h == hit).map(|(_, pull)| *pull);
        self.played
            .iter()
            .filter_map(|p| {
                let pull = self.groove.pull(p.hit).or_else(|| late(&p.hit))?;
                let line = song.tempo.beats_at(Seconds(p.at)).0 + pull;
                Some((p.event.id.clone(), song.tempo.seconds_at(Beats(line)).0))
            })
            .collect()
    }
}

/// The lines a group's own groove gives its events.
#[derive(Debug, Default)]
pub struct Pattern {
    /// The line of each event in a slot, s.
    lines: BTreeMap<EventId, f64>,
    /// The stretches no groove was learned from, each with why.
    guided: Vec<((f64, f64), String)>,
}

impl Pattern {
    /// Learned from every stretch of the song, its slots on sixteenths,
    /// and on triplets too when `triplets`.
    #[must_use]
    pub fn read(song: &Song, group: &EditGroup, triplets: bool) -> Pattern {
        let performance = Performance::of(song, group, Base::Recorded);
        let last = group.events.iter().map(|e| e.at).fold(0.0, f64::max);
        // A downbeat pushed early is the stretch's first event, not the
        // last of the one before.
        let pushed = |t: f64| t - written::sixteenth(song, t) / 2.0;
        let mut out = Pattern::default();
        for (name, from, to) in stretches(song, group) {
            let within = (pushed(from), pushed(to));
            if !performance.played.iter().any(|p| p.at >= within.0 && p.at < within.1) {
                continue;
            }
            let bars = (from.max(0.0), to.min(last + 0.001));
            let why = match performance.learn(song, bars, within, triplets) {
                Some(learned) if !learned.groove.slots.is_empty() => {
                    out.lines.extend(learned.lines(song));
                    continue;
                }
                Some(_) => "nothing is played there bar after bar",
                None => "too few bars to learn its groove from",
            };
            out.guided.push((within, format!("{name}: {why}, so quantized as Guided")));
        }
        out
    }

    /// The line of the slot `event` is played in; none when it is in none.
    #[must_use]
    pub fn line(&self, event: &Event) -> Option<f64> {
        self.lines.get(&event.id).copied()
    }

    /// Why the stretch `event` is in has no groove, when it has none.
    #[must_use]
    pub fn why_guided(&self, event: &Event) -> Option<&str> {
        self.guided
            .iter()
            .find(|((from, to), _)| *from <= event.at && event.at < *to)
            .map(|(_, why)| why.as_str())
    }
}

/// The stretches a groove is learned over, by name: the song's sections,
/// else runs of [`RUN`] bars from the first event's, the last run taking
/// the bars left over.
fn stretches(song: &Song, group: &EditGroup) -> Vec<(String, f64, f64)> {
    if !song.sections.is_empty() {
        return song.sections.iter().map(|s| (s.name.clone(), s.span.from, s.span.to)).collect();
    }
    let times = || group.events.iter().map(|e| e.at);
    let (Some(first), Some(last)) = (times().min_by(f64::total_cmp), times().max_by(f64::total_cmp)) else {
        return Vec::new();
    };
    let bar_of = |t: f64| song.tempo.bar_at(Seconds(t + written::sixteenth(song, t) / 2.0)).bar;
    let (first, last) = (bar_of(first), bar_of(last));
    let start = |bar: i32| song.tempo.seconds_at(Beats(bar_start(song, bar))).0;
    let runs = ((last - first + 1) / RUN).max(1);
    (0..runs)
        .map(|run| {
            let from = first + run * RUN;
            let to = if run + 1 == runs { last + 1 } else { from + RUN };
            (format!("bars {from}–{}", to - 1), start(from), start(to))
        })
        .collect()
}
