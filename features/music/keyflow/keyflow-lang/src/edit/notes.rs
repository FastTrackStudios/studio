//! Selected notes, and what changes them: MuseScore's normal mode.
//!
//! A selection is a list of [`Pick`]s: a note or a rest of a voice, or one
//! notehead of a chord of notes. [`change`] does a [`Change`] to all of
//! them, or, when it cannot, to none, and leaves the picks on what they
//! were on (a note moved past another of its chord is still the one
//! picked).
//!
//! Everything that writes notes into time goes through [`lay`]: what was
//! there is cut, what is left of it becomes rest, and a note over a barline
//! is written as two, tied, so a bar always adds up.

use std::collections::{BTreeMap, BTreeSet};

use chord_chart::chart::melody::{beams, tuplets};
use chord_chart::core::TupletRatio;

use super::commit::write_bars;
use super::input::{Outcome, Pos, Score};
use super::music::{Bar, CHORD, Duration, Event, EventKind, GRACES, MARKS, Pitch, Value};
use crate::text::chart::parse_chart;

/// One selected note, rest or notehead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pick {
    pub bar: usize,
    /// Where it starts in the bar.
    pub tick: u32,
    /// Its voice, 0 to 3.
    pub voice: u8,
    /// The note of a chord of notes, as [`Event::notes`] counts them; none
    /// for the whole of it (a single note, a chord, a rest).
    pub head: Option<u8>,
}

impl Pick {
    #[must_use]
    pub const fn pos(self) -> Pos {
        Pos {
            bar: self.bar,
            tick: self.tick,
        }
    }

    /// Whether `self` is `other`, or the chord `other` is a note of.
    #[must_use]
    pub fn covers(self, other: Self) -> bool {
        (self.bar, self.tick, self.voice) == (other.bar, other.tick, other.voice) && (self.head.is_none() || self.head == other.head)
    }
}

/// What can be done to selected notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Moved this many staff steps, as the key spells them (a drag,
    /// Alt+Shift+↑ ↓).
    Steps(i32),
    /// A semitone up or down (↑ ↓).
    Semitone(bool),
    /// An octave up or down (Ctrl+↑ ↓).
    Octave(bool),
    /// Given an accidental, −2 to +2; given the one they all have, back to
    /// the key signature's.
    Accidental(i8),
    /// Spelled the next way that sounds the same (J).
    Respell,
    /// Made this long (1–7), their dots gone.
    Length(Value),
    /// Dotted, or undotted when they all are (`.`).
    Dot,
    /// Twice as long (`true`), or half (W, Q).
    Double(bool),
    /// Longer or shorter by a dot (Shift+W, Shift+Q).
    ByDot(bool),
    /// Tied to the next note of the same pitch, or untied (T).
    Tie,
    /// Made rests; a note of a chord, taken out of it (Delete).
    Delete,
    /// Given an articulation ([`MARKS`]), or rid of it when all have it.
    Mark(u8),
    /// Given a grace note a step below each, or rid of it when all have one.
    Grace,
    /// Their stems turned the other way, or back (X); one beam's, together.
    FlipStem,
    /// A tremolo of one stroke through the stem more than they all have:
    /// one, two, three, then none.
    Tremolo,
    /// Each made this many notes in its time, the first it and the others
    /// rests (Ctrl+2–9).
    Tuplet(u8),
    /// A slur from the first to the last (a note alone, to the next), or
    /// the one there taken off (S).
    Slur,
    /// One beam over those of a bar, a note alone left by itself; written
    /// already, the meter's own again.
    Beam,
    /// Rhythmic slashes as long, or slashes made notes (/).
    Slashes,
    /// Their bars' values split with ties where the meter groups its beats.
    Regroup,
    /// Held through the rests after them, up to the next note (Alt+W).
    Extend,
    /// Moved to this voice, 0 to 3, where they are (Ctrl+Alt+1–4).
    Voice(u8),
    /// Voices 1 and 2 exchanged in their bars.
    ExchangeVoices,
}

/// An event's address: voice, bar, index in the bar.
type Address = (u8, usize, usize);

/// The event `pick` is on.
fn index_of(score: &Score, pick: Pick) -> Option<usize> {
    let bar = score.voice_bars(pick.voice).get(pick.bar)?;
    let i = bar.index_at(pick.tick)?;
    (bar.starts()[i] == pick.tick).then_some(i)
}

/// The note or rest `pick` is on.
#[must_use]
pub fn event_of(score: &Score, pick: Pick) -> Option<Event> {
    index_of(score, pick).map(|i| score.voice_bars(pick.voice)[pick.bar].events[i])
}

/// What a page draws at `at` in `voice` as a pick: the note or rest
/// sounding there (a page may draw a long one as two, tied), and of a chord
/// its note `nth` from the lowest up.
#[must_use]
pub fn drawn(score: &Score, at: Pos, voice: u8, nth: Option<u8>) -> Option<Pick> {
    let bar = score.voice_bars(voice).get(at.bar)?;
    let i = bar.index_at(at.tick)?;
    let notes = bar.events[i].notes();
    let head = nth.and_then(|nth| {
        let mut upward: Vec<usize> = (0..notes.len()).collect();
        upward.sort_by_key(|h| notes[*h].step());
        upward.get(usize::from(nth)).and_then(|h| u8::try_from(*h).ok())
    });
    let tick = bar.starts()[i];
    settled(
        score,
        Pick {
            bar: at.bar,
            tick,
            voice,
            head,
        },
    )
}

/// `pick`, when what it is on is still there, on a single note as a whole.
#[must_use]
pub fn settled(score: &Score, pick: Pick) -> Option<Pick> {
    let notes = event_of(score, pick)?.notes().len();
    let head = pick.head.filter(|h| notes > 1 && usize::from(*h) < notes);
    Some(Pick { head, ..pick })
}

/// `picks` in order, each once, without those no longer there or part of
/// another.
pub fn settle(score: &Score, picks: &mut Vec<Pick>) {
    let mut kept: Vec<Pick> = picks.iter().filter_map(|p| settled(score, *p)).collect();
    // A whole chord sorts before its notes (`None` first).
    kept.sort_unstable();
    kept.dedup_by(|next, kept| kept.covers(*next));
    *picks = kept;
}

/// `pick` added to `picks`, or taken out when it is there (Ctrl+click): a
/// note of a chord picked whole leaves the others picked.
pub fn toggle(score: &Score, picks: &mut Vec<Pick>, pick: Pick) {
    let Some(pick) = settled(score, pick) else { return };
    if let Some(i) = picks.iter().position(|p| *p == pick) {
        picks.remove(i);
    } else if let Some(i) = picks.iter().position(|p| p.covers(pick)) {
        picks.remove(i);
        let notes = event_of(score, pick).map_or(0, |event| event.notes().len());
        let others = (0u8..).take(notes).map(Some).filter(|head| *head != pick.head);
        picks.extend(others.map(|head| Pick { head, ..pick }));
    } else {
        picks.push(pick);
    }
    settle(score, picks);
}

/// The voices written anywhere in `bars`, and `also`.
fn voices_in(score: &Score, bars: std::ops::RangeInclusive<usize>, also: &[u8]) -> Vec<u8> {
    (0..4u8)
        .filter(|v| also.contains(v) || score.voice_bars(*v).iter().enumerate().any(|(i, b)| b.written && bars.contains(&i)))
        .collect()
}

/// Every note and rest from `from` to `to`, whichever is first, both in it
/// (Shift+click).
#[must_use]
pub fn between(score: &Score, from: Pick, to: Pick) -> Vec<Pick> {
    let end_of = |p: Pick| Pos {
        bar: p.bar,
        tick: p.tick + event_of(score, p).map_or(1, |e| e.duration.ticks()),
    };
    let start = from.pos().min(to.pos());
    let end = end_of(from).max(end_of(to));
    let mut out = Vec::new();
    for voice in voices_in(score, start.bar..=end.bar, &[from.voice, to.voice]) {
        out.extend(spanned(score, voice, start, end));
    }
    out.sort_unstable();
    out
}

/// `voice`'s notes and rests that start in `[start, end)`.
fn spanned(score: &Score, voice: u8, start: Pos, end: Pos) -> Vec<Pick> {
    let bars = score.voice_bars(voice);
    let last = end.bar.min(bars.len().saturating_sub(1));
    (start.bar..=last)
        .filter_map(|bar| Some((bar, bars.get(bar)?)))
        .flat_map(|(bar, line)| line.starts().into_iter().map(move |tick| Pos { bar, tick }))
        .filter(|at| *at >= start && *at < end)
        .map(|at| Pick {
            bar: at.bar,
            tick: at.tick,
            voice,
            head: None,
        })
        .collect()
}

/// Every note and rest of the bars `from` to `to`.
#[must_use]
pub fn in_bars(score: &Score, from: usize, to: usize) -> Vec<Pick> {
    let (from, to) = (from.min(to), from.max(to));
    let end = Pos { bar: to + 1, tick: 0 };
    let mut out: Vec<Pick> = voices_in(score, from..=to, &[])
        .into_iter()
        .flat_map(|voice| spanned(score, voice, Pos { bar: from, tick: 0 }, end))
        .collect();
    out.sort_unstable();
    out
}

/// The note or rest after `pick` in its voice, or before it (→ ←).
#[must_use]
pub fn beside(score: &Score, pick: Pick, forward: bool) -> Option<Pick> {
    let bars = score.voice_bars(pick.voice);
    let starts = bars.get(pick.bar)?.starts();
    let at = |bar: usize, tick: u32| Pick {
        bar,
        tick,
        voice: pick.voice,
        head: None,
    };
    if forward {
        return match starts.iter().find(|s| **s > pick.tick) {
            Some(tick) => Some(at(pick.bar, *tick)),
            None => (pick.bar + 1 < bars.len()).then(|| at(pick.bar + 1, 0)),
        };
    }
    match starts.iter().rev().find(|s| **s < pick.tick) {
        Some(tick) => Some(at(pick.bar, *tick)),
        None => {
            let bar = pick.bar.checked_sub(1)?;
            Some(at(bar, bars[bar].starts().last().copied().unwrap_or(0)))
        }
    }
}

/// The note of `pick`'s chord above it, or below (Alt+↑ ↓); from the whole
/// chord, its top or bottom note.
#[must_use]
pub fn within(score: &Score, pick: Pick, up: bool) -> Option<Pick> {
    let notes = event_of(score, pick)?.notes().len();
    let head = match (pick.head, up) {
        _ if notes < 2 => return None,
        (None, true) => notes - 1,
        (None, false) => 0,
        (Some(h), true) => (usize::from(h) + 1).min(notes - 1),
        (Some(h), false) => usize::from(h).saturating_sub(1),
    };
    Some(Pick {
        head: u8::try_from(head).ok(),
        ..pick
    })
}

/// What → and ← select of what is at `pick`: a chord's top note, anything
/// else whole.
#[must_use]
pub fn top(score: &Score, pick: Pick) -> Pick {
    let whole = Pick { head: None, ..pick };
    within(score, whole, true).unwrap_or(whole)
}

/// What is selected, as MuseScore's status bar says it: one thing by name,
/// more by how many.
#[must_use]
pub fn describe(score: &Score, picks: &[Pick]) -> Option<String> {
    let (first, last) = (picks.first()?, picks.last()?);
    if picks.len() > 1 {
        let notes = picks
            .iter()
            .filter(|p| event_of(score, **p).is_some_and(|e| e.pitch().is_some()))
            .count();
        let rests = picks.len() - notes;
        let count = |n: usize, what: &str| match n {
            0 => None,
            1 => Some(format!("1 {what}")),
            n => Some(format!("{n} {what}s")),
        };
        let what: Vec<String> = [count(notes, "note"), count(rests, "rest")].into_iter().flatten().collect();
        let bars = if first.bar == last.bar {
            format!("bar {}", first.bar + 1)
        } else {
            format!("bars {}–{}", first.bar + 1, last.bar + 1)
        };
        return Some(format!("{} · {bars}", what.join(" and ")));
    }
    let event = event_of(score, *first)?;
    let notes = event.notes();
    let what = match (event.kind, first.head.and_then(|h| notes.get(usize::from(h)))) {
        (_, Some(note)) => format!("Note {} of a chord", note.name()),
        (EventKind::Rest, _) => "Rest".to_owned(),
        (EventKind::Slash, _) => "Slash".to_owned(),
        _ if notes.len() == 1 => format!("Note {}", notes[0].name()),
        _ => format!("Chord {}", notes.iter().map(|p| p.name()).collect::<Vec<_>>().join(" ")),
    };
    let beat = f64::from(first.tick) / f64::from(Value::Quarter.ticks()) + 1.0;
    let beat = format!("{beat:.2}");
    let beat = beat.trim_end_matches('0').trim_end_matches('.');
    Some(format!(
        "{what} · {} · voice {} · bar {}, beat {beat}",
        event.duration.name().to_lowercase(),
        first.voice + 1,
        first.bar + 1
    ))
}

/// `change` done to `picks`: to all of them, or to none, with why.
///
/// A pick in a bar that plays an earlier bar again is that bar's, where the
/// edit is written.
pub fn change(score: &mut Score, picks: &mut Vec<Pick>, change: Change) -> Outcome {
    let mut told = None;
    for pick in picks.iter_mut() {
        if let Some(src) = score.replays.get(pick.bar).copied().flatten() {
            told = Some(format!(
                "Bar {} plays bar {} again: changed at bar {}",
                pick.bar + 1,
                src + 1,
                src + 1
            ));
            pick.bar = src;
        }
    }
    settle(score, picks);
    if picks.is_empty() {
        return Outcome::refuse("Select a note to change");
    }
    let (was, was_picks) = (score.clone(), picks.clone());
    match apply(score, picks, change) {
        Ok(mut out) => {
            out.note = out.note.or(told);
            mend_slurs(&was, score, &mut out.changed);
            settle(score, picks);
            out
        }
        Err(why) => {
            *score = was;
            *picks = was_picks;
            Outcome::refuse(why)
        }
    }
}

fn apply(score: &mut Score, picks: &mut Vec<Pick>, change: Change) -> Result<Outcome, String> {
    for pick in picks.iter() {
        editable(score, pick.voice, pick.bar)?;
    }
    match change {
        Change::Steps(by) => repitch(score, picks, true, |p, _, key| {
            let to = Pitch::from_step(p.step() + by);
            Pitch::new(to.letter, altered(key, to), to.octave)
        }),
        Change::Semitone(up) => repitch(score, picks, true, |p, staying, key| {
            let mut to = semitone(p, up, key);
            // Past the chord's other notes, to the next pitch that's free.
            while staying.contains(&to.midi()) {
                to = semitone(to, up, key);
            }
            to
        }),
        Change::Octave(up) => repitch(score, picks, true, |p, _, _| p.octave_shift(up)),
        Change::Respell => repitch(score, picks, false, |p, _, _| p.respelled()),
        Change::Accidental(alter) => {
            let all = picked_in_keys(score, picks)
                .iter()
                .all(|(p, of_key)| p.alter == alter && (alter != 0 || p.natural || *of_key != 0));
            repitch(score, picks, false, |p, _, key| {
                if all {
                    Pitch::new(p.letter, altered(key, p), p.octave)
                } else {
                    // A natural on a note that is one already is a courtesy.
                    Pitch::new(p.letter, alter, p.octave).with_natural(alter == 0 && p.alter == 0 && altered(key, p) == 0)
                }
            })
        }
        Change::Length(value) => relength(score, picks, |d| Some(Duration { value, dots: 0, ..d })),
        Change::Dot => {
            let all = picks.iter().filter_map(|p| event_of(score, *p)).all(|e| e.duration.dots > 0);
            relength(score, picks, |d| Some(Duration { dots: u8::from(!all), ..d }))
        }
        Change::Double(up) => relength(score, picks, |d| {
            let index = d.value.index() as usize;
            let to = if up { index + 1 } else { index.checked_sub(1)? };
            Value::ALL.get(to).map(|value| Duration { value: *value, ..d })
        }),
        Change::ByDot(up) => relength(score, picks, |d| {
            let index = d.value.index() as usize;
            Some(match (up, d.dots) {
                (true, 0) if d.value != Value::Whole => Duration { dots: 1, ..d },
                (true, _) => Duration {
                    value: *Value::ALL.get(index + 1)?,
                    dots: 0,
                    ..d
                },
                (false, 0) => Duration {
                    value: *Value::ALL.get(index.checked_sub(1)?)?,
                    dots: 1,
                    ..d
                },
                (false, _) => Duration { dots: 0, ..d },
            })
        }),
        Change::Tie => tie(score, picks),
        Change::Delete => delete(score, picks),
        Change::Mark(mark) => mark_all(score, picks, mark),
        Change::Grace => grace(score, picks),
        Change::FlipStem => super::stems::flip(score, picks),
        Change::Tremolo => tremolo(score, picks),
        Change::Tuplet(notes) => divide(score, picks, notes),
        Change::Slur => slur(score, picks),
        Change::Beam => beam(score, picks),
        Change::Slashes => super::slashes::toggle(score, picks),
        Change::Regroup => super::regroup::regroup(score, picks),
        Change::Extend => super::regroup::extend(score, picks),
        Change::Voice(voice) => super::voices::move_to(score, picks, voice),
        Change::ExchangeVoices => super::voices::exchange(score, picks),
    }
}

/// Why `voice`'s line in `bar` takes no edit, if it does not.
pub(super) fn editable(score: &Score, voice: u8, bar: usize) -> Result<(), String> {
    if let Some(why) = score.read_only.get(bar).and_then(Option::as_ref) {
        return Err(format!("Bar {} is read-only: {why}", bar + 1));
    }
    match score.voice_bars(voice).get(bar) {
        None => Err(format!("There is no bar {}", bar + 1)),
        Some(Bar { locked: Some(why), .. }) => Err(format!("Bar {} cannot be edited here: {why}", bar + 1)),
        Some(_) => Ok(()),
    }
}

/// What the key signature `key` makes of `p`'s letter.
fn altered(key: &[i8; 7], p: Pitch) -> i8 {
    key[p.step().rem_euclid(7) as usize]
}

/// A semitone from `p`, spelled as the key has it if it does, else a
/// natural, else with a sharp going up and a flat going down.
fn semitone(p: Pitch, up: bool, key: &[i8; 7]) -> Pitch {
    let midi = p.midi() + if up { 1 } else { -1 };
    let in_key = (p.step() - 2..=p.step() + 2)
        .map(Pitch::from_step)
        .map(|n| Pitch::new(n.letter, altered(key, n), n.octave))
        .find(|n| n.midi() == midi);
    in_key.unwrap_or_else(|| p.semitone(up))
}

/// The pitches picked.
#[must_use]
pub fn picked_notes(score: &Score, picks: &[Pick]) -> Vec<Pitch> {
    picks
        .iter()
        .flat_map(|p| {
            let notes = event_of(score, *p).map(|e| e.notes()).unwrap_or_default();
            match p.head {
                Some(h) => notes.get(usize::from(h)).copied().into_iter().collect(),
                None => notes,
            }
        })
        .collect()
}

/// [`picked_notes`], each with what its bar's key signature makes of its
/// letter.
#[must_use]
pub fn picked_in_keys(score: &Score, picks: &[Pick]) -> Vec<(Pitch, i8)> {
    let of = |pick: &Pick| {
        let key = score.key_at(pick.bar);
        picked_notes(score, &[*pick]).into_iter().map(move |p| (p, altered(&key, p)))
    };
    picks.iter().flat_map(of).collect()
}

/// What everything selected has in common: what a toolbar lights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Common {
    /// Their length, when it is the same.
    pub value: Option<Value>,
    /// All dotted.
    pub dotted: bool,
    /// The tuplet they are all in the ratio of.
    pub tuplet: Option<TupletRatio>,
    /// All rests.
    pub rests: bool,
    /// All tied into the next note.
    pub tied: bool,
    /// Under one slur, from the first to the last.
    pub slurred: bool,
    /// Under one beam written by hand, from the first to the last.
    pub beamed: bool,
    /// The accidental they all have against the key signature.
    pub accidental: Option<i8>,
    /// The articulations all have ([`MARKS`], a bit each).
    pub marks: u32,
    /// The bar and beat the first of them starts in, and the last ends in,
    /// from 1.
    pub over: [(u32, u8); 2],
}

impl Common {
    /// Whether they all have the articulation called `name` ([`MARKS`]).
    #[must_use]
    pub fn marked(&self, name: &str) -> bool {
        MARKS
            .iter()
            .position(|mark| *mark == name)
            .is_some_and(|i| self.marks >> i & 1 == 1)
    }
}

/// What `picks` have in common: `None` with nothing selected.
#[must_use]
pub fn common(score: &Score, picks: &[Pick]) -> Option<Common> {
    let events: Vec<Event> = picks.iter().filter_map(|pick| event_of(score, *pick)).collect();
    let first = events.first()?;
    let all = |has: fn(&Event) -> bool| events.iter().all(has);
    let sounding = || events.iter().filter(|event| event.kind != EventKind::Rest);
    let against = |(pitch, of_key): &(Pitch, i8)| (pitch.alter != *of_key).then_some(pitch.alter);
    let place = |voice: u8, at: Pos| {
        let beat = score.voice_bars(voice).get(at.bar).map_or(0, |bar| at.tick / bar.beat.max(1)) + 1;
        (at.bar as u32 + 1, u8::try_from(beat).unwrap_or(u8::MAX))
    };
    let starts = picks.iter().map(|pick| place(pick.voice, pick.pos())).min()?;
    let ends = picks
        .iter()
        .zip(&events)
        .map(|(pick, event)| {
            place(
                pick.voice,
                Pos {
                    tick: pick.tick + event.duration.ticks() - 1,
                    ..pick.pos()
                },
            )
        })
        .max()?;
    let pitches = picked_in_keys(score, picks);
    let accidental = pitches.first().and_then(against);
    Some(Common {
        value: Some(first.duration.value).filter(|value| events.iter().all(|event| event.duration.value == *value)),
        dotted: all(|event| event.duration.dots > 0),
        tuplet: first
            .duration
            .tuplet
            .filter(|_| events.iter().all(|event| event.duration.tuplet == first.duration.tuplet)),
        rests: all(|event| event.kind == EventKind::Rest),
        tied: sounding().next().is_some() && sounding().all(|event| event.tie),
        slurred: sounding().next().is_some_and(|event| event.slur_start) && sounding().last().is_some_and(|event| event.slur_stop),
        beamed: sounding().next().is_some_and(|event| event.beam.0) && sounding().last().is_some_and(|event| event.beam.1),
        accidental: accidental.filter(|_| pitches.iter().all(|pitch| against(pitch) == accidental)),
        marks: sounding().map(|event| event.marks).reduce(|a, b| a & b).unwrap_or(0),
        over: [starts, ends],
    })
}

/// The event after `at` in its voice (or before it), over barlines.
fn neighbour(score: &Score, (voice, bar, i): Address, forward: bool) -> Option<Address> {
    let bars = score.voice_bars(voice);
    if forward {
        return if i + 1 < bars[bar].events.len() {
            Some((voice, bar, i + 1))
        } else {
            bars.get(bar + 1).filter(|b| !b.events.is_empty()).map(|_| (voice, bar + 1, 0))
        };
    }
    match i.checked_sub(1) {
        Some(i) => Some((voice, bar, i)),
        None => {
            let bar = bar.checked_sub(1)?;
            bars[bar].events.len().checked_sub(1).map(|i| (voice, bar, i))
        }
    }
}

fn at(score: &Score, (voice, bar, i): Address) -> &Event {
    &score.voice_bars(voice)[bar].events[i]
}

/// The pitches that stay when the notes `moved` move: those of the chord at
/// `address`, and of the chords it is tied to with notes that move too.
fn staying(score: &Score, moved: &BTreeMap<Address, Vec<usize>>, address: Address) -> Vec<i32> {
    let tied = |forward: bool| {
        std::iter::successors(Some(address), move |from| {
            let next = neighbour(score, *from, forward)?;
            let first = if forward { *from } else { next };
            at(score, first).tie.then_some(next)
        })
    };
    tied(false)
        .chain(tied(true))
        .filter_map(|address| Some((at(score, address).notes(), moved.get(&address)?)))
        .flat_map(|(notes, heads)| notes.into_iter().enumerate().filter(move |(h, _)| !heads.contains(h)))
        .map(|(_, note)| note.midi())
        .collect()
}

/// The notes picked given the pitch `to` makes of theirs (and of the pitches
/// [`staying`] in their chord), and with them the notes they are tied to: a
/// tied note is one note. With `graces`, the grace notes before them too,
/// whose place is by the note's lowest.
fn repitch(score: &mut Score, picks: &mut [Pick], graces: bool, to: impl Fn(Pitch, &[i32], &[i8; 7]) -> Pitch) -> Result<Outcome, String> {
    let mut heads: BTreeSet<(Address, usize)> = BTreeSet::new();
    let mut open: Vec<(Address, usize)> = Vec::new();
    for pick in picks.iter() {
        let Some(i) = index_of(score, *pick) else { continue };
        let address = (pick.voice, pick.bar, i);
        let all = 0..at(score, address).notes().len();
        open.extend(all.filter(|h| pick.head.is_none_or(|p| usize::from(p) == *h)).map(|h| (address, h)));
    }
    if open.is_empty() {
        return Err("A rest has no pitch".to_owned());
    }
    while let Some((address, h)) = open.pop() {
        if !heads.insert((address, h)) {
            continue;
        }
        let midi = at(score, address).notes()[h].midi();
        for forward in [true, false] {
            let Some(next) = neighbour(score, address, forward) else { continue };
            let tied = if forward { at(score, address).tie } else { at(score, next).tie };
            if let Some(h) = at(score, next).notes().iter().position(|p| tied && p.midi() == midi) {
                open.push((next, h));
            }
        }
    }
    let mut events: BTreeMap<Address, Vec<usize>> = BTreeMap::new();
    for (address, h) in heads {
        events.entry(address).or_default().push(h);
    }
    let staying: BTreeMap<Address, Vec<i32>> = events.keys().map(|on| (*on, staying(score, &events, *on))).collect();
    let mut changed = BTreeSet::new();
    for ((voice, bar, i), moved) in events {
        editable(score, voice, bar)?;
        let key = score.key_at(bar);
        let event = &mut score.line_mut(voice)[bar].events[i];
        let mut notes: Vec<(usize, Pitch)> = event.notes().into_iter().enumerate().collect();
        let others = staying[&(voice, bar, i)].as_slice();
        let none: &[i32] = &[];
        let before = event.grace.iter_mut().flatten().filter(|_| graces && moved.contains(&0));
        let heads = notes.iter_mut().filter(|(h, _)| moved.contains(h));
        for (note, others) in heads.map(|(_, note)| (note, others)).chain(before.map(|note| (note, none))) {
            *note = to(*note, others, &key);
            if !(0..=127).contains(&note.midi()) || note.octave < 0 {
                return Err("That is as far as a note goes".to_owned());
            }
        }
        notes.sort_by_key(|(_, p)| (p.midi(), p.step()));
        // Two notes of a chord on one pitch are one.
        let mut kept: Vec<Pitch> = Vec::new();
        let mut place = BTreeMap::new();
        for (h, note) in notes {
            if kept
                .last()
                .is_none_or(|k| (k.letter, k.alter, k.octave) != (note.letter, note.alter, note.octave))
            {
                kept.push(note);
            }
            place.insert(h, kept.len() - 1);
        }
        event.set_notes(&kept);
        let tick = score.voice_bars(voice)[bar].starts()[i];
        for pick in picks.iter_mut().filter(|p| (p.voice, p.bar, p.tick) == (voice, bar, tick)) {
            pick.head = pick
                .head
                .and_then(|h| place.get(&usize::from(h)))
                .and_then(|h| u8::try_from(*h).ok());
        }
        changed.insert(bar);
    }
    // A chord's other notes may have been tied to what moved.
    untie(score, &mut changed);
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// The events picked made as long as `to` says, first to last: longer, what
/// follows is written over (and is no longer picked); shorter, rest is left.
/// Past the end of its tuplet, a note goes on tied ([`lay_from`]).
fn relength(score: &mut Score, picks: &mut Vec<Pick>, to: impl Fn(Duration) -> Option<Duration>) -> Result<Outcome, String> {
    let mut changed = BTreeSet::new();
    let mut kept = Vec::new();
    // How far each voice has been written.
    let mut cut = false;
    let mut written: [Pos; 4] = [Pos::default(); 4];
    for pick in picks.iter() {
        if pick.pos() < written[usize::from(pick.voice & 3)] {
            // Written over by the one before; the same chord's other note
            // stays picked.
            if kept.iter().any(|k: &Pick| (k.pos(), k.voice) == (pick.pos(), pick.voice)) {
                kept.push(*pick);
            }
            continue;
        }
        let Some(event) = event_of(score, *pick) else { continue };
        let Some(duration) = to(event.duration) else {
            return Err("It is as long, or as short, as it can be".to_owned());
        };
        kept.push(*pick);
        let laid = lay_from(score, pick.voice, pick.pos(), Event { duration, ..event })?;
        written[usize::from(pick.voice & 3)] = laid.end;
        cut |= laid.cut;
        changed.extend(laid.changed);
    }
    *picks = kept;
    untie(score, &mut changed);
    Ok(Outcome {
        refused: cut.then(|| "Cut at the end of the chart".to_owned()),
        short: cut,
        ..Outcome::bars(changed.into_iter().collect())
    })
}

/// What [`lay`] did.
pub(super) struct Laid {
    /// The bars it wrote in.
    pub changed: Vec<usize>,
    /// Where what it wrote ends.
    pub end: Pos,
    /// Whether some of it did not fit before the chart's end.
    pub cut: bool,
}

/// `events` written into `voice`'s line one after another from `from`, over
/// what is there. One that runs over a barline is written as two, tied;
/// what is left of one written over becomes rest.
///
/// # Errors
/// A bar it reaches that takes no edit, or a tuplet over a barline.
pub(super) fn lay(score: &mut Score, voice: u8, from: Pos, events: &[Event]) -> Result<Laid, String> {
    let mut changed = Vec::new();
    let mut at = from;
    let mut chunk: Vec<Event> = Vec::new();
    let mut chunk_from = from.tick;
    let mut cut = false;
    let bars = score.voice_bars(voice).len();
    let flush = |score: &mut Score, bar: usize, tick: u32, chunk: &mut Vec<Event>, changed: &mut Vec<usize>| {
        if chunk.is_empty() {
            return Ok(());
        }
        editable(score, voice, bar)?;
        if let Some(src) = score.replays.get(bar).copied().flatten() {
            return Err(format!(
                "Bar {} plays bar {} again, so a note cannot run on into it",
                bar + 1,
                src + 1
            ));
        }
        changed.push(bar);
        score.line_mut(voice)[bar].write(tick, std::mem::take(chunk));
        Ok::<(), String>(())
    };
    'events: for event in events {
        let mut left = event.duration.ticks();
        let mut first = true;
        while left > 0 {
            if at.bar >= bars {
                cut = true;
                break 'events;
            }
            let length = score.voice_bars(voice)[at.bar].length;
            let part = left.min(length.saturating_sub(at.tick));
            if part > 0 {
                chunk.extend(parts(event, part, first, part == left)?);
                first = false;
                left -= part;
                at.tick += part;
            }
            if at.tick >= length {
                flush(score, at.bar, chunk_from, &mut chunk, &mut changed)?;
                at = Pos { bar: at.bar + 1, tick: 0 };
                chunk_from = 0;
            }
        }
    }
    if at.bar < bars {
        flush(score, at.bar, chunk_from, &mut chunk, &mut changed)?;
    }
    Ok(Laid { changed, end: at, cut })
}

/// `event` written into `voice`'s line from `at` on ([`lay`]). Longer than
/// what is left of the tuplet `at` is in, it fills that and goes on after it
/// in plain values, tied, as MuseScore writes it.
pub(super) fn lay_from(score: &mut Score, voice: u8, at: Pos, event: Event) -> Result<Laid, String> {
    let tuplet = score.voice_bars(voice).get(at.bar).and_then(|bar| bar.tuplet_at(at.tick));
    let Some((_, to, ratio)) = tuplet.filter(|(_, to, _)| at.tick + event.duration.ticks() > *to) else {
        return lay(score, voice, at, &[event]);
    };
    let mut values = Duration::split_tuplet(to - at.tick, ratio);
    if values.iter().map(|value| value.ticks()).sum::<u32>() != to - at.tick {
        return Err("That is longer than what is left of the tuplet".to_owned());
    }
    let inside = values.len();
    let filled: u32 = values.iter().map(|value| value.written()).sum();
    values.extend(Duration::split(event.duration.written().saturating_sub(filled)));
    let parts = tied_as(&event, values, true, true);
    let mut laid = lay(score, voice, at, &parts[..inside])?;
    let after = lay(score, voice, laid.end, &parts[inside..])?;
    laid.changed.extend(after.changed);
    Ok(Laid {
        changed: laid.changed,
        ..after
    })
}

/// `ticks` of `event`, the `first` of it or the `last` or both: as it is
/// when that is all of it, else as values that add up to them, tied.
fn parts(event: &Event, ticks: u32, first: bool, last: bool) -> Result<Vec<Event>, String> {
    if event.duration.ticks() == ticks {
        return Ok(vec![*event]);
    }
    if event.duration.tuplet.is_some() {
        return Err("A tuplet does not run over the barline".to_owned());
    }
    Ok(tied_as(event, Duration::split(ticks), first, last))
}

/// `event`, or the `first` of it or the `last`, as `values` tied: what
/// starts on it on the first of them, what ends on it on the last.
fn tied_as(event: &Event, values: Vec<Duration>, first: bool, last: bool) -> Vec<Event> {
    let n = values.len();
    values
        .into_iter()
        .enumerate()
        .map(|(i, duration)| {
            let (starts, ends) = (first && i == 0, last && i + 1 == n);
            Event {
                duration,
                tie: event.kind != EventKind::Rest && (!ends || event.tie),
                marks: if starts { event.marks } else { 0 },
                grace: if starts { event.grace } else { [None; 2] },
                slur_start: starts && event.slur_start,
                slur_stop: ends && event.slur_stop,
                beam: (starts && event.beam.0, ends && event.beam.1),
                ..*event
            }
        })
        .collect()
}

/// Whether the note at `address` is tied and leads to none of its pitches.
fn is_loose_tie(score: &Score, address: Address) -> bool {
    let event = at(score, address);
    if event.kind == EventKind::Slash {
        return event.tie && neighbour(score, address, true).is_none_or(|n| at(score, n).kind != EventKind::Slash);
    }
    let next = neighbour(score, address, true).map(|n| at(score, n).notes()).unwrap_or_default();
    event.tie && !event.notes().iter().any(|p| next.iter().any(|n| n.midi() == p.midi()))
}

/// Ties that lead to no note of the same pitch taken off, in `changed` bars
/// and out of the bars before them, which are changed too.
pub(super) fn untie(score: &mut Score, changed: &mut BTreeSet<usize>) {
    for voice in 0..4u8 {
        let mut dead: Vec<Address> = Vec::new();
        for (b, bar) in score.voice_bars(voice).iter().enumerate() {
            let before = changed.contains(&(b + 1));
            if !(changed.contains(&b) || before) || editable(score, voice, b).is_err() {
                continue;
            }
            for i in 0..bar.events.len() {
                let last = i + 1 == bar.events.len();
                if (changed.contains(&b) || last) && is_loose_tie(score, (voice, b, i)) {
                    dead.push((voice, b, i));
                }
            }
        }
        for (voice, bar, i) in dead {
            score.line_mut(voice)[bar].events[i].tie = false;
            changed.insert(bar);
        }
    }
}

/// Notes copied: each voice's line from the first of them to the end of the
/// last, what was not selected between them silent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Phrase {
    voices: Vec<(u8, Vec<Event>)>,
}

impl Phrase {
    /// How many notes it has, a chord's each one.
    #[must_use]
    pub fn notes(&self) -> usize {
        self.voices.iter().flat_map(|(_, line)| line).map(|event| event.notes().len()).sum()
    }

    /// The phrase at double its length, or half. Two wholes tied are a
    /// whole doubled: no longer value is written.
    ///
    /// # Errors
    /// Halved, one of its notes would be shorter than a 64th.
    pub fn stretched(&self, double: bool) -> Result<Phrase, String> {
        let voices = self.voices.iter().map(|(voice, line)| {
            let mut out = Vec::with_capacity(line.len());
            for event in line {
                let value = event.duration.value;
                let to = if double {
                    value.index() as usize + 1
                } else {
                    value.index().checked_sub(1).ok_or("They are too short to halve")? as usize
                };
                match Value::ALL.get(to) {
                    Some(value) => out.push(Event {
                        duration: Duration {
                            value: *value,
                            ..event.duration
                        },
                        ..*event
                    }),
                    None => {
                        let sounds = !event.notes().is_empty();
                        out.push(Event {
                            tie: sounds,
                            slur_stop: false,
                            ..*event
                        });
                        out.push(Event {
                            slur_start: false,
                            marks: 0,
                            grace: [None; 2],
                            ..*event
                        });
                    }
                }
            }
            Ok((*voice, out))
        });
        Ok(Phrase {
            voices: voices.collect::<Result<_, String>>()?,
        })
    }
}

/// `line` with no tie out of its last note, and no slur with one end in it.
fn close_ends(line: &mut [Event]) {
    if let Some(last) = line.last_mut() {
        last.tie = false;
    }
    let (_, loose) = paired(line.iter().copied().enumerate());
    for (i, stop) in loose {
        *slur_end(&mut line[i], stop) = false;
    }
}

/// `picks` copied, their lengths, ties, slurs and articulations with them,
/// across barlines and voices. A tie or a slur to a note left out is not.
///
/// # Errors
/// Nothing selected, or part of a tuplet: it has no length of its own.
pub fn copy(score: &Score, picks: &[Pick]) -> Result<Phrase, String> {
    let mut picks = picks.to_vec();
    settle(score, &mut picks);
    let (Some(from), Some(to)) = (picks.iter().map(|p| p.pos()).min(), picks.iter().map(|p| reach(score, *p)).max()) else {
        return Err("Select the notes to copy".to_owned());
    };
    let voices: BTreeSet<u8> = picks.iter().map(|p| p.voice).collect();
    let mut phrase = Phrase::default();
    for voice in voices {
        let mut line = Vec::new();
        // Up to where the voice's own first note is: silent.
        let mut at = from;
        for on in spanned(score, voice, from, to) {
            line.extend(silence(score, voice, at, on.pos()));
            at = reach(score, on);
            let Some(event) = event_of(score, on) else { continue };
            let here: Vec<&Pick> = picks.iter().filter(|p| p.voice == voice && p.pos() == on.pos()).collect();
            let mut kept = event;
            if here.is_empty() {
                kept = Event::rest(event.duration);
            } else if !here.iter().any(|p| p.head.is_none()) {
                let notes = event.notes();
                let heads: Vec<Pitch> = here.iter().filter_map(|p| notes.get(usize::from(p.head?)).copied()).collect();
                kept.set_notes(&heads);
            }
            line.push(kept);
        }
        close_ends(&mut line);
        if !whole_tuplets(&line) {
            return Err("Part of a tuplet cannot be copied: select all of it".to_owned());
        }
        phrase.voices.push((voice, line));
    }
    Ok(phrase)
}

/// Whether `line` written at `at` would break the tuplet that place is
/// inside: not at its start, nor notes of its own ratio that fit in it.
fn breaks_tuplet(score: &Score, voice: u8, at: Pos, line: &[Event]) -> bool {
    let bar = score.voice_bars(voice).get(at.bar);
    let Some((from, to, ratio)) = bar.and_then(|bar| bar.tuplet_at(at.tick)) else {
        return false;
    };
    let ticks: u32 = line.iter().map(|event| event.duration.ticks()).sum();
    let fits = at.tick + ticks <= to && line.iter().all(|event| event.duration.tuplet == Some(ratio));
    at.tick != from && !fits
}

/// The rest sounding through `at` in `voice` made two that meet there: a
/// range of notes starts and ends where one does.
fn part_rest(score: &mut Score, voice: u8, at: Pos) {
    let Some(bar) = score.line_mut(voice).get_mut(at.bar) else { return };
    let Some(i) = bar.index_at(at.tick) else { return };
    let (start, rest) = (bar.starts()[i], bar.events[i]);
    if start == at.tick || rest.kind != EventKind::Rest || rest.marks != 0 || rest.duration.tuplet.is_some() {
        return;
    }
    let ticks = [at.tick - start, start + rest.duration.ticks() - at.tick];
    let parts = ticks.into_iter().flat_map(Duration::split).map(Event::rest);
    bar.events.splice(i..=i, parts);
}

/// `phrase` written from `at` on, over what is there, and all of it, its
/// rests too, selected in place of `picks`: a line of one voice into
/// `voice`, more into their own.
pub fn paste(score: &mut Score, picks: &mut Vec<Pick>, voice: u8, at: Pos, phrase: &Phrase) -> Outcome {
    let (was, mut changed, mut cut) = (score.clone(), BTreeSet::new(), false);
    let mut pasted = Vec::new();
    for (own, line) in &phrase.voices {
        let into = if phrase.voices.len() == 1 { voice } else { *own };
        if breaks_tuplet(score, into, at, line) {
            *score = was;
            return Outcome::refuse("That place is inside a tuplet");
        }
        match lay(score, into, at, line) {
            Ok(laid) => {
                changed.extend(laid.changed);
                cut |= laid.cut;
                pasted.push((into, laid.end));
            }
            Err(why) => {
                *score = was;
                return Outcome::refuse(why);
            }
        }
    }
    if pasted.is_empty() {
        return Outcome::refuse("Copy some notes first (Ctrl+C)");
    }
    let changed = mended(&was, score, changed);
    // Its rests may have been grouped with those around it.
    for (voice, end) in &pasted {
        part_rest(score, *voice, at);
        part_rest(score, *voice, *end);
    }
    *picks = pasted.into_iter().flat_map(|(voice, end)| spanned(score, voice, at, end)).collect();
    settle(score, picks);
    Outcome {
        refused: cut.then(|| "Cut at the end of the chart".to_owned()),
        short: cut,
        ..Outcome::bars(changed)
    }
}

/// `picks` taken from where they are, or copied (`keep`), and written as much
/// later or earlier as `to` is from `held`, one of them: a phrase dragged.
pub fn carry(score: &mut Score, picks: &mut Vec<Pick>, held: Pos, to: Pos, keep: bool) -> Outcome {
    let Some(first) = picks.iter().min_by_key(|p| p.pos()).copied() else {
        return Outcome::default();
    };
    let by = ticks_to(score, first.voice, to) - ticks_to(score, first.voice, held);
    let Some(at) = pos_at(score, first.voice, ticks_to(score, first.voice, first.pos()) + by) else {
        return Outcome::refuse("There is no room before the first bar");
    };
    let phrase = match copy(score, picks) {
        Ok(phrase) => phrase,
        Err(why) => return Outcome::refuse(why),
    };
    let (was, own) = (score.clone(), picks.clone());
    let taken = if keep {
        Outcome::default()
    } else {
        change(score, picks, Change::Delete)
    };
    let mut out = if taken.refused.is_some() {
        taken.clone()
    } else {
        paste(score, picks, first.voice, at, &phrase)
    };
    // Refused, or cut short: a phrase is moved whole or not at all.
    if out.refused.is_some() {
        (*score, *picks) = (was, own);
        out.changed.clear();
        return out;
    }
    out.changed.extend(taken.changed);
    out.changed.sort_unstable();
    out.changed.dedup();
    out
}

/// How far into the chart `at` is, in ticks.
pub(super) fn ticks_to(score: &Score, voice: u8, at: Pos) -> i64 {
    let before: u32 = score.voice_bars(voice).iter().take(at.bar).map(|bar| bar.length).sum();
    i64::from(before + at.tick)
}

/// The place `ticks` into the chart; none before it. Past its end is the
/// bar after the last.
pub(super) fn pos_at(score: &Score, voice: u8, ticks: i64) -> Option<Pos> {
    let mut tick = u32::try_from(ticks).ok()?;
    let bars = score.voice_bars(voice);
    for (bar, line) in bars.iter().enumerate() {
        if tick < line.length {
            return Some(Pos { bar, tick });
        }
        tick -= line.length;
    }
    Some(Pos { bar: bars.len(), tick: 0 })
}

/// `picks` written again right after themselves, and selected there (R).
pub fn repeat(score: &mut Score, picks: &mut Vec<Pick>) -> Outcome {
    let end = picks.iter().map(|p| reach(score, *p)).max().unwrap_or_default();
    let voice = picks.first().map_or(0, |p| p.voice);
    match copy(score, picks) {
        Ok(_) if end.bar >= score.voice_bars(voice).len() => Outcome {
            short: true,
            ..Outcome::refuse("There is no room after them")
        },
        Ok(phrase) => paste(score, picks, voice, end, &phrase),
        Err(why) => Outcome::refuse(why),
    }
}

/// Where the note at `pick` ends by itself: the next bar's start for a
/// bar's end, the last one's too.
fn reach(score: &Score, pick: Pick) -> Pos {
    let end = pick.tick + event_of(score, pick).map_or(0, |event| event.duration.ticks());
    match score.voice_bars(pick.voice).get(pick.bar) {
        Some(bar) if end < bar.length => Pos { bar: pick.bar, tick: end },
        _ => Pos {
            bar: pick.bar + 1,
            tick: 0,
        },
    }
}

/// Silence from `from` to `to`, as long as what is there, note for note:
/// a tuplet's stays in it. Of a note sounding through either end, the part
/// between them.
fn silence(score: &Score, voice: u8, from: Pos, to: Pos) -> Vec<Event> {
    let bars = score.voice_bars(voice);
    let mut out = Vec::new();
    for (bar, line) in bars.iter().enumerate().take(to.bar + 1).skip(from.bar) {
        let first = if bar == from.bar { from.tick } else { 0 };
        let last = if bar == to.bar { to.tick } else { line.length };
        for (event, start) in line.events.iter().zip(line.starts()) {
            let end = start + event.duration.ticks();
            let (start, until) = (start.max(first), end.min(last));
            if start >= until {
                continue;
            }
            if until - start == event.duration.ticks() {
                out.push(Event::rest(event.duration));
            } else {
                out.extend(
                    Duration::split_in(until - start, event.duration.tuplet)
                        .into_iter()
                        .map(Event::rest),
                );
            }
        }
    }
    out
}

/// Whether every tuplet `line` has notes of is all there.
fn whole_tuplets(line: &[Event]) -> bool {
    let written: Vec<_> = line.iter().map(|event| (event.duration.tuplet, event.duration.written())).collect();
    let whole: usize = tuplets(&written).iter().map(|(from, to, _)| to - from).sum();
    whole == line.iter().filter(|event| event.duration.tuplet.is_some()).count()
}

/// The last of the notes `pick`'s is tied through, itself when it isn't.
pub(super) fn tied_on(score: &Score, pick: Pick) -> Pick {
    let Some(i) = index_of(score, pick) else { return pick };
    let (_, bar, tick) = place(score, last_tied(score, (pick.voice, pick.bar, i)));
    Pick { bar, tick, ..pick }
}

/// [`tied_on`], by address.
fn last_tied(score: &Score, address: Address) -> Address {
    let mut last = address;
    while at(score, last).tie
        && let Some(next) = neighbour(score, last, true)
    {
        last = next;
    }
    last
}

/// Where the note at `pick` ends, those it is tied through with it: the
/// next bar's start for a bar's end, unless it is the last.
#[must_use]
pub fn end_of(score: &Score, pick: Pick) -> Pos {
    let last = tied_on(score, pick);
    let end = last.tick + event_of(score, last).map_or(0, |event| event.duration.ticks());
    let bars = score.voice_bars(pick.voice);
    if end >= bars[last.bar].length && last.bar + 1 < bars.len() {
        Pos {
            bar: last.bar + 1,
            tick: 0,
        }
    } else {
        Pos { bar: last.bar, tick: end }
    }
}

/// `pitch` added to the chord at `pick`, and to each note it is tied on to.
pub(super) fn add_note(score: &mut Score, pick: Pick, pitch: Pitch) -> Result<Vec<usize>, String> {
    editable(score, pick.voice, pick.bar)?;
    let last = tied_on(score, pick);
    let mut next = index_of(score, pick).map(|i| (pick.voice, pick.bar, i));
    let mut changed = BTreeSet::new();
    while let Some(address) = next {
        let mut notes = at(score, address).notes();
        if notes.is_empty() {
            return Err("A rest takes no notes".to_owned());
        }
        if notes
            .iter()
            .any(|p| (p.letter, p.alter, p.octave) == (pitch.letter, pitch.alter, pitch.octave))
        {
            return Err("That note is in the chord already".to_owned());
        }
        if notes.len() >= CHORD {
            return Err(format!("A chord of notes holds {CHORD} notes at most here"));
        }
        notes.push(pitch);
        notes.sort_by_key(|p| (p.midi(), p.step()));
        let (voice, bar, i) = address;
        let tick = score.voice_bars(voice)[bar].starts()[i];
        score.line_mut(voice)[bar].events[i].set_notes(&notes);
        changed.insert(bar);
        next = if (bar, tick) < (last.bar, last.tick) {
            neighbour(score, address, true)
        } else {
            None
        };
    }
    Ok(changed.into_iter().collect())
}

/// A slur over `picks` in each voice, from the first note to the last; one
/// already there, taken off. One note's goes to the next, past those it is
/// tied through.
fn slur(score: &mut Score, picks: &[Pick]) -> Result<Outcome, String> {
    let notes: Vec<Address> = addresses(score, picks)
        .into_iter()
        .filter(|a| at(score, *a).pitch().is_some())
        .collect();
    let mut changed = BTreeSet::new();
    for line in notes.chunk_by(|a, b| a.0 == b.0) {
        let (Some(&first), Some(&last)) = (line.first(), line.last()) else {
            continue;
        };
        let after = |from| {
            std::iter::successors(neighbour(score, from, true), |a| neighbour(score, *a, true)).find(|a| at(score, *a).pitch().is_some())
        };
        let last = if first == last {
            after(last_tied(score, first)).ok_or("There is no note after it to slur to")?
        } else {
            last
        };
        for (voice, bar, _) in [first, last] {
            editable(score, voice, bar)?;
            changed.insert(bar);
        }
        toggle_slur(score, first, last)?;
    }
    if changed.is_empty() {
        return Err("A slur goes over notes: select some".to_owned());
    }
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// The slur from `from` to `to` taken off, or put there when there is none.
///
/// # Errors
/// The text can't write it: a note has one `(` and one `)`, and they pair
/// as brackets do.
fn toggle_slur(score: &mut Score, from: Address, to: Address) -> Result<(), String> {
    let ends = (place(score, from), place(score, to));
    let mut whole = slurs(score).whole;
    let on = !whole.remove(&ends);
    if on {
        if whole.iter().any(|(start, _)| *start == ends.0) {
            return Err("Two slurs cannot start on one note".to_owned());
        }
        if whole.iter().any(|(_, stop)| *stop == ends.1) {
            return Err("Two slurs cannot end on one note".to_owned());
        }
        whole.insert(ends);
    }
    for ((voice, bar, i), stop) in [(from, false), (to, true)] {
        *slur_end(&mut score.line_mut(voice)[bar].events[i], stop) = on;
    }
    if slurs(score).whole != whole {
        return Err("Slurs cannot cross: one has to be all inside the other".to_owned());
    }
    Ok(())
}

/// One beam over `picks` in each voice and bar, whatever the meter's is (one
/// note: no beam); written by hand already, taken off.
fn beam(score: &mut Score, picks: &[Pick]) -> Result<Outcome, String> {
    let short = |a: &Address| at(score, *a).pitch().is_some() && at(score, *a).duration.value.lilypond() >= 8;
    let notes: Vec<Address> = addresses(score, picks).into_iter().filter(short).collect();
    let mut changed = BTreeSet::new();
    for line in notes.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        let (Some(&(voice, bar, first)), Some(&(_, _, last))) = (line.first(), line.last()) else {
            continue;
        };
        editable(score, voice, bar)?;
        let events = &mut score.line_mut(voice)[bar].events;
        let there = beams(events.iter().map(|event| event.beam));
        for &(from, to) in there.iter().filter(|(from, to)| *from <= last && *to >= first) {
            events[from].beam.0 = false;
            events[to].beam.1 = false;
        }
        if !there.contains(&(first, last)) {
            events[first].beam.0 = true;
            events[last].beam.1 = true;
        }
        changed.insert(bar);
    }
    if changed.is_empty() {
        return Err("A beam joins eighths and shorter: select some".to_owned());
    }
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// Where a note is: its voice, bar and tick.
type Place = (u8, usize, u32);

/// One end of a slur: the note it is on, and whether it stops there.
type SlurEnd = (Place, bool);

/// A line's slurs: where each whole one starts and stops, and the ends with
/// no other.
#[derive(Default)]
struct Slurs {
    whole: BTreeSet<(Place, Place)>,
    loose: BTreeSet<SlurEnd>,
}

fn place(score: &Score, (voice, bar, i): Address) -> Place {
    (voice, bar, score.voice_bars(voice)[bar].starts()[i])
}

const fn slur_end(event: &mut Event, stop: bool) -> &mut bool {
    if stop { &mut event.slur_stop } else { &mut event.slur_start }
}

/// The slur ends of `line` paired as brackets are, one slur inside another:
/// the whole ones, and the ends with no other (`true`, one that stops).
fn paired<T: Copy>(line: impl Iterator<Item = (T, Event)>) -> (Vec<(T, T)>, Vec<(T, bool)>) {
    let (mut open, mut whole, mut loose) = (Vec::new(), Vec::new(), Vec::new());
    for (at, event) in line {
        if event.slur_stop {
            match open.pop() {
                Some(start) => whole.push((start, at)),
                None => loose.push((at, true)),
            }
        }
        if event.slur_start {
            open.push(at);
        }
    }
    loose.extend(open.into_iter().map(|at| (at, false)));
    (whole, loose)
}

/// Every voice's slurs.
fn slurs(score: &Score) -> Slurs {
    let mut all = Slurs::default();
    for voice in 0..4u8 {
        let bars = score.voice_bars(voice).iter().enumerate();
        let (whole, loose) = paired(bars.flat_map(|(bar, line)| {
            let places = line.starts().into_iter().map(move |tick| (voice, bar, tick));
            places.zip(line.events.iter().copied())
        }));
        all.whole.extend(whole);
        all.loose.extend(loose);
    }
    all
}

/// Whether the slur end `end` is on a note now.
fn has_end(score: &Score, ((voice, bar, tick), stop): SlurEnd) -> bool {
    let Some(line) = score.voice_bars(voice).get(bar) else {
        return false;
    };
    let mut notes = line.starts().into_iter().zip(&line.events);
    notes.any(|(start, event)| start == tick && if stop { event.slur_stop } else { event.slur_start })
}

/// Whether `voice`'s line in `bar` is written there and takes an edit.
fn takes_edit(score: &Score, voice: u8, bar: usize) -> bool {
    let replayed = score.replays.get(bar).copied().flatten().is_some();
    !replayed && editable(score, voice, bar).is_ok()
}

/// The slur end `end` taken off, and whether it could be.
fn drop_end(score: &mut Score, ((voice, bar, tick), stop): SlurEnd) -> bool {
    if !takes_edit(score, voice, bar) {
        return false;
    }
    let line = &mut score.line_mut(voice)[bar];
    let Some(i) = line.index_at(tick) else { return false };
    *slur_end(&mut line.events[i], stop) = false;
    true
}

/// The end to take off for `loose`: itself, unless the slur it is of in
/// `was` still has both ends. Then a slur inside that one lost its other
/// end, and the brackets left pair wrong: that slur's end.
fn end_to_drop(was: &Slurs, score: &Score, loose: SlurEnd) -> SlurEnd {
    let left = |(start, stop): &(Place, Place)| {
        let (start, stop) = ((*start, false), (*stop, true));
        match (has_end(score, start), has_end(score, stop)) {
            (true, false) => Some(start),
            (false, true) => Some(stop),
            _ => None,
        }
    };
    let (at, stops) = loose;
    let own = was.whole.iter().find(|(start, stop)| at == if stops { *stop } else { *start });
    let Some(own) = own.filter(|own| left(own).is_none()) else {
        return loose;
    };
    let inside = was.whole.iter().filter(|slur| own.0 < slur.0 && slur.1 < own.1);
    inside.filter_map(left).find(|end| end.1 == stops).unwrap_or(loose)
}

/// The slurs an edit left with one end taken off: those whole in `was`.
pub(super) fn mend_slurs(was: &Score, score: &mut Score, changed: &mut Vec<usize>) {
    if changed.is_empty() {
        return;
    }
    let before = slurs(was);
    let mut stuck = BTreeSet::new();
    loop {
        let now = slurs(score).loose;
        let Some(loose) = now.difference(&before.loose).find(|end| !stuck.contains(*end)).copied() else {
            break;
        };
        let end = end_to_drop(&before, score, loose);
        if !drop_end(score, end) {
            stuck.insert(loose);
        } else if !changed.contains(&end.0.1) {
            changed.push(end.0.1);
        }
    }
    changed.sort_unstable();
}

/// The ties and slurs an edit of `was` in the bars `changed` left with one
/// end taken off. Every bar changed, those too.
pub(super) fn mended(was: &Score, score: &mut Score, changed: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut changed = changed.into_iter().collect();
    untie(score, &mut changed);
    let mut changed = changed.into_iter().collect();
    mend_slurs(was, score, &mut changed);
    changed
}

/// `text` without the ties and slur ends that lead nowhere, in any voice, as
/// bars put in, taken out or moved leave them. The rest is as written, and
/// all of it when nothing is loose.
///
/// # Errors
/// The text does not read, or a bar with a loose end can't be written back.
pub fn mend_after_bars(text: &str) -> Result<String, String> {
    let mut text = text.to_owned();
    // A bar that is played again takes its loose ends out of each of its
    // replays, which may leave another: until none is left.
    loop {
        let chart = parse_chart(&text)?;
        let mut score = Score::from_text(&text, &chart);
        let changed = without_loose_ends(&mut score);
        if changed.is_empty() {
            return Ok(text);
        }
        let mended = write_bars(&text, &chart, &score, &changed)?;
        if mended == text {
            return Ok(text);
        }
        text = mended;
    }
}

/// Every loose tie and slur end taken off, where the bar takes an edit; the
/// bars that changed. One that may lead into a bar that can't be read here
/// (a locked one) stays.
fn without_loose_ends(score: &mut Score) -> Vec<usize> {
    let mut changed = BTreeSet::new();
    let locked = |score: &Score, voice: u8, bar: usize| score.voice_bars(voice).get(bar).is_some_and(|line| line.locked.is_some());
    for voice in 0..4u8 {
        for bar in 0..score.voice_bars(voice).len() {
            let notes = score.voice_bars(voice)[bar].events.len();
            for i in 0..notes {
                let hidden = i + 1 == notes && locked(score, voice, bar + 1);
                if !hidden && takes_edit(score, voice, bar) && is_loose_tie(score, (voice, bar, i)) {
                    score.line_mut(voice)[bar].events[i].tie = false;
                    changed.insert(bar);
                }
            }
        }
    }
    for end in slurs(score).loose {
        let ((voice, bar, _), stop) = end;
        let mut beyond = if stop { 0..bar } else { bar + 1..score.voice_bars(voice).len() };
        if !beyond.any(|other| locked(score, voice, other)) && drop_end(score, end) {
            changed.insert(bar);
        }
    }
    changed.into_iter().collect()
}

/// The events picked, each once.
fn addresses(score: &Score, picks: &[Pick]) -> BTreeSet<Address> {
    picks.iter().filter_map(|p| Some((p.voice, p.bar, index_of(score, *p)?))).collect()
}

/// The notes picked tied to the next, which has to be the same pitch; all
/// tied already, untied.
fn tie(score: &mut Score, picks: &[Pick]) -> Result<Outcome, String> {
    let notes: Vec<Address> = addresses(score, picks)
        .into_iter()
        .filter(|a| at(score, *a).pitch().is_some())
        .collect();
    if notes.is_empty() {
        return Err("A rest cannot be tied".to_owned());
    }
    let ties = |a: &Address| {
        neighbour(score, *a, true).is_some_and(|n| {
            let next = at(score, n).notes();
            at(score, *a).notes().iter().any(|p| next.iter().any(|q| q.midi() == p.midi()))
        })
    };
    let able: Vec<Address> = notes.iter().copied().filter(ties).collect();
    if able.is_empty() {
        return Err("The next note is not the same pitch: enter it first, or use T in note input".to_owned());
    }
    let on = !able.iter().all(|a| at(score, *a).tie);
    for (voice, bar, i) in &able {
        score.line_mut(*voice)[*bar].events[*i].tie = on;
    }
    Ok(Outcome::bars(
        able.iter().map(|a| a.1).collect::<BTreeSet<_>>().into_iter().collect(),
    ))
}

/// The events picked made rests, a note of a chord taken out of it.
pub(super) fn delete(score: &mut Score, picks: &mut [Pick]) -> Result<Outcome, String> {
    let mut changed = silence_tuplets(score, picks);
    for address in addresses(score, picks) {
        let (voice, bar, i) = address;
        let event = *at(score, address);
        if event.pitch().is_none() && event.kind != EventKind::Slash {
            continue;
        }
        let tick = score.voice_bars(voice)[bar].starts()[i];
        let here = |p: &&Pick| (p.voice, p.bar, p.tick) == (voice, bar, tick);
        let whole = picks.iter().filter(here).any(|p| p.head.is_none());
        let gone: Vec<usize> = picks.iter().filter(here).filter_map(|p| p.head.map(usize::from)).collect();
        let left: Vec<Pitch> = event
            .notes()
            .into_iter()
            .enumerate()
            .filter(|(h, _)| !whole && !gone.contains(h))
            .map(|(_, p)| p)
            .collect();
        let slot = &mut score.line_mut(voice)[bar].events[i];
        if left.is_empty() {
            *slot = Event::rest(event.duration);
        } else {
            slot.set_notes(&left);
        }
        changed.insert(bar);
    }
    untie(score, &mut changed);
    for &bar in &changed {
        for voice in 0..4u8 {
            if picks.iter().any(|p| (p.voice, p.bar) == (voice, bar)) {
                score.line_mut(voice)[bar].regroup_rests();
            }
        }
    }
    // What is there now: the rest, or the chord's other notes.
    for pick in picks.iter_mut() {
        let bar = &score.voice_bars(pick.voice)[pick.bar];
        pick.tick = bar.index_at(pick.tick).map_or(0, |i| bar.starts()[i]);
        pick.head = None;
    }
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// The tuplets `picks` have all of, or a rest of when there is nothing else
/// in them, made plain rest. The bars that changed.
fn silence_tuplets(score: &mut Score, picks: &[Pick]) -> BTreeSet<usize> {
    let mut changed = BTreeSet::new();
    for pick in picks {
        let bar = &score.voice_bars(pick.voice)[pick.bar];
        let Some((from, to, _)) = bar.tuplet_at(pick.tick) else { continue };
        let picked = |tick: u32| {
            picks
                .iter()
                .any(|p| (p.voice, p.bar, p.tick, p.head) == (pick.voice, pick.bar, tick, None))
        };
        let mut inside = bar
            .starts()
            .into_iter()
            .zip(&bar.events)
            .filter(|(tick, _)| (from..to).contains(tick));
        let empty = inside.clone().all(|(_, event)| event.kind == EventKind::Rest);
        if empty || inside.all(|(tick, _)| picked(tick)) {
            score.line_mut(pick.voice)[pick.bar].silence_tuplet(from, to);
            changed.insert(pick.bar);
        }
    }
    changed
}

/// `first` made the first of a tuplet of `notes`, each `duration`, the
/// others rests to fill.
pub(super) fn tuplet_of(first: Event, duration: Duration, notes: u8) -> Vec<Event> {
    let mut group = vec![Event::rest(duration); usize::from(notes)];
    group[0] = Event {
        duration,
        tie: false,
        ..first
    };
    group
}

/// Each note or rest picked made the first of `notes` in its time, the
/// others rests to fill.
fn divide(score: &mut Score, picks: &[Pick], notes: u8) -> Result<Outcome, String> {
    let mut changed = BTreeSet::new();
    for (voice, bar, tick) in picks.iter().map(|p| (p.voice, p.bar, p.tick)).collect::<BTreeSet<_>>() {
        let Some(i) = index_of(
            score,
            Pick {
                voice,
                bar,
                tick,
                head: None,
            },
        ) else {
            continue;
        };
        let event = *at(score, (voice, bar, i));
        let duration = event.duration.divided(notes)?;
        let group = tuplet_of(event, duration, notes);
        let line = &mut score.line_mut(voice)[bar];
        line.events.splice(i..=i, group);
        line.written = true;
        changed.insert(bar);
    }
    untie(score, &mut changed);
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// Where the notes picked are, rests left out; an error when all are rests,
/// which take no `mark` but a fermata.
pub(super) fn marked_notes(score: &Score, picks: &[Pick], mark: &str) -> Result<Vec<Address>, String> {
    let notes: Vec<Address> = addresses(score, picks)
        .into_iter()
        .filter(|a| at(score, *a).pitch().is_some() || (mark == "fermata" && at(score, *a).kind == EventKind::Rest))
        .collect();
    if notes.is_empty() {
        return Err(format!("A rest takes no {mark}"));
    }
    Ok(notes)
}

/// The notes picked given a tremolo of one stroke more than they all have,
/// or rid of it after three.
fn tremolo(score: &mut Score, picks: &[Pick]) -> Result<Outcome, String> {
    let notes = marked_notes(score, picks, "tremolo")?;
    let strokes: Vec<u32> = ["tremolo1", "tremolo2", "tremolo3"]
        .iter()
        .filter_map(|name| MARKS.iter().position(|mark| mark == name))
        .map(|i| 1 << i)
        .collect();
    let every = strokes.iter().fold(0u32, |all, bit| all | bit);
    let had = notes.iter().map(|a| at(score, *a).marks).reduce(|a, b| a & b).unwrap_or(0);
    let next = match strokes.iter().rposition(|bit| had & bit != 0) {
        Some(i) => strokes.get(i + 1).copied().unwrap_or(0),
        None => strokes[0],
    };
    for (voice, bar, i) in &notes {
        let event = &mut score.line_mut(*voice)[*bar].events[*i];
        event.marks = (event.marks & !every) | next;
    }
    Ok(Outcome::bars(
        notes.iter().map(|a| a.1).collect::<BTreeSet<_>>().into_iter().collect(),
    ))
}

/// The bits of the marks called `names` ([`MARKS`]).
pub(super) fn bits(names: &[&str]) -> u32 {
    let of = |name: &&str| MARKS.iter().position(|mark| mark == name).map_or(0, |i| 1_u32 << i);
    names.iter().map(of).fold(0, |all, bit| all | bit)
}

/// The notes picked given a grace note a step below, in the key, or rid of
/// their grace notes when all have some written.
fn grace(score: &mut Score, picks: &[Pick]) -> Result<Outcome, String> {
    let notes = marked_notes(score, picks, "grace note")?;
    let bit = bits(&["grace"]);
    let on = !notes.iter().all(|a| at(score, *a).marks & bit != 0);
    for (voice, bar, i) in &notes {
        let key = score.key_at(*bar);
        let event = &mut score.line_mut(*voice)[*bar].events[*i];
        if !on {
            event.marks &= !bit;
            event.grace = [None; 2];
        } else if event.marks & bit == 0
            && let Some(note) = event.pitch()
        {
            let below = Pitch::from_step(note.step() - 1);
            if below.octave < 0 {
                return Err("That is as far as a note goes".to_owned());
            }
            let alter = key[below.step().rem_euclid(7) as usize];
            event.marks = (event.marks & !bits(&GRACES)) | bit;
            event.grace = [Some(Pitch::new(below.letter, alter, below.octave)), None];
        }
    }
    Ok(Outcome::bars(
        notes.iter().map(|a| a.1).collect::<BTreeSet<_>>().into_iter().collect(),
    ))
}

/// The notes picked given articulation `mark`, or rid of it; of [`GRACES`], a
/// note has one.
fn mark_all(score: &mut Score, picks: &[Pick], mark: u8) -> Result<Outcome, String> {
    let name = MARKS.get(usize::from(mark)).ok_or("There is no such mark")?;
    let notes = marked_notes(score, picks, name)?;
    let bit = 1u32 << mark;
    let instead = if GRACES.contains(name) { bits(&GRACES) } else { 0 };
    let on = !notes.iter().all(|a| at(score, *a).marks & bit != 0);
    for (voice, bar, i) in &notes {
        let event = &mut score.line_mut(*voice)[*bar].events[*i];
        event.marks = if on { (event.marks & !instead) | bit } else { event.marks & !bit };
        if instead & !bit != 0 {
            event.grace = [None; 2];
        }
    }
    Ok(Outcome::bars(
        notes.iter().map(|a| a.1).collect::<BTreeSet<_>>().into_iter().collect(),
    ))
}
