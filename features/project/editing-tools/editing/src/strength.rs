//! How strong each hit plays its sample: read off its level, or as a hand
//! set it. The one rule: the samples play by it, the hit markers show it,
//! and [`EditRequest::SetStrength`](crate::EditRequest::SetStrength)
//! changes it.
//!
//! A strength is a MIDI velocity, 1 to 127. A hit measures 20 to 127 over
//! its drum's own range of levels, at least 24 dB of it, a ghost at most 50.

use alloc::{collections::BTreeMap, format, string::String, vec::Vec};

use serde::{Deserialize, Serialize};

use crate::{
    ClassLabel, EditGroup, EditOutcome, EditingAction, Event, EventId, EventMark, Flag, Playing, RequestError, Song, Where,
    events::SAME_STROKE,
};

/// What becomes of the strength of the chosen hits.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StrengthChange {
    /// Every one this strong: 1 to 127.
    To { velocity: u8 },
    /// Each this much stronger than it plays now, or weaker (below 0);
    /// it stays within 1 to 127.
    By { velocity: i16 },
    /// Each this much of the way from how it plays now to its own drum's
    /// median among the chosen hits: 0 changes nothing, 100 makes them
    /// equal. Ghosts are left as they are.
    Even { percent: f64 },
    /// As measured again: what a hand set is forgotten.
    Measured,
}

/// The useful dynamic range of one drum, measured in dBFS.
#[derive(Clone, Copy, Debug)]
pub struct Dynamics {
    soft: f64,
    hard: f64,
}

impl Dynamics {
    /// Ignores isolated peaks and leaves at least 24 dB for soft strokes.
    #[must_use]
    pub fn measured(mut peaks: Vec<f64>) -> Option<Self> {
        peaks.retain(|level| level.is_finite());
        let last = peaks.len().checked_sub(1)?;
        peaks.sort_by(f64::total_cmp);
        let percentile = |q: f64| {
            let pos = last as f64 * q;
            // Cut to the whole number below: never negative.
            let below = pos as usize;
            let a = peaks[below];
            a + (peaks[(below + 1).min(last)] - a) * (pos - below as f64)
        };
        let hard = percentile(0.98);
        Some(Self {
            soft: percentile(0.03).min(hard - 24.0),
            hard,
        })
    }

    /// How strong a hit of this level is. The live trigger's peak can go
    /// through the same.
    #[must_use]
    pub fn velocity(self, peak_db: f64, ghost: bool) -> u8 {
        let position = ((peak_db - self.soft) / (self.hard - self.soft)).clamp(0.0, 1.0);
        let velocity = rounded(20.0 + position * 107.0);
        if ghost { velocity.min(50) } else { velocity }
    }
}

/// The nearest strength.
fn rounded(velocity: f64) -> u8 {
    (velocity.clamp(1.0, 127.0) + 0.5) as u8
}

/// One attack heard: the hit, where, and how strong.
#[derive(Clone, Copy, Debug)]
pub struct Strike<'a> {
    pub event: &'a Event,
    /// Project seconds.
    pub at: f64,
    /// Its drum's note.
    pub pitch: u8,
    /// Which hearing of the hit this is: 0 the one nearest to where it was
    /// recorded, more where its item was copied.
    pub time: u64,
    /// What its level gives.
    pub measured: u8,
}

impl Strike<'_> {
    /// How strong it plays: as a hand set it, else as measured.
    #[must_use]
    pub fn strength(&self) -> u8 {
        self.event.velocity.unwrap_or(self.measured).clamp(1, 127)
    }
}

/// One strike for each stroke that can be heard, in time. None for a hit in
/// doubt, a bleed or a false double, nor for a drum with no note.
#[must_use]
pub fn strikes<'a>(playing: &Playing<'_>, group: &'a EditGroup) -> Vec<Strike<'a>> {
    let notes = group.written_notes();
    let mut pieces = BTreeMap::<u8, Vec<Strike<'a>>>::new();
    for event in &group.events {
        let Some(&pitch) = notes.get(&event.class) else { continue };
        if [Flag::Unsure, Flag::Bleed, Flag::FalseDouble]
            .into_iter()
            .any(|flag| event.has(flag))
            || !event.peak_db.is_finite()
        {
            continue;
        }
        // Heard more than once where its item was copied. The one nearest to
        // where it was recorded is the first: a copy before it changes
        // nothing about it.
        let mut heard = playing.heard(event);
        heard.sort_by(|a, b| (a - event.at).abs().total_cmp(&(b - event.at).abs()));
        for (time, at) in (0..).zip(heard) {
            if at.is_finite() && at >= 0.0 {
                pieces.entry(pitch).or_default().push(Strike {
                    event,
                    at,
                    pitch,
                    time,
                    measured: 0,
                });
            }
        }
    }
    let mut result = Vec::new();
    for mut hits in pieces.into_values() {
        hits.sort_by(|a, b| a.at.total_cmp(&b.at));
        // A slice edge can put two detections on the same frame. Retain
        // the hand edit first, then the stronger attack. A real flam stays.
        hits.dedup_by(|next, prev| {
            if next.at - prev.at >= SAME_STROKE {
                return false;
            }
            let rank = |strike: &Strike<'_>| (strike.event.velocity.is_some(), strike.event.peak_db);
            if rank(next) > rank(prev) {
                *prev = *next;
            }
            true
        });
        let Some(range) = Dynamics::measured(hits.iter().map(|hit| hit.event.peak_db).collect()) else {
            continue;
        };
        result.extend(hits.into_iter().map(|hit| Strike {
            measured: range.velocity(hit.event.peak_db, hit.event.has(Flag::Ghost)),
            ..hit
        }));
    }
    result.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.pitch.cmp(&b.pitch)));
    result
}

/// Each hit's first strike: how strong it is, by its id.
#[must_use]
pub fn by_hit<'a>(playing: &Playing<'_>, group: &'a EditGroup) -> BTreeMap<&'a EventId, Strike<'a>> {
    let mut found = BTreeMap::<&EventId, Strike<'a>>::new();
    for strike in strikes(playing, group) {
        found
            .entry(&strike.event.id)
            .and_modify(|had| {
                if strike.time < had.time {
                    *had = strike;
                }
            })
            .or_insert(strike);
    }
    found
}

/// The hits a [`SetStrength`](crate::EditRequest::SetStrength) is about:
/// those named, or every one playing at `place`, of `classes` when given.
///
/// # Errors
///
/// A section named isn't there.
pub fn set(
    song: &Song,
    group: &EditGroup,
    ids: &[EventId],
    place: &Where,
    classes: &[ClassLabel],
    change: StrengthChange,
) -> Result<EditOutcome, RequestError> {
    let spans = song.spans(place)?;
    let playing = song.playing(group);
    let strikes = by_hit(&playing, group);
    let chosen: Vec<(&Event, Option<&Strike<'_>>)> = group
        .events
        .iter()
        .filter(|event| ids.is_empty() || ids.contains(&event.id))
        .filter(|event| classes.is_empty() || classes.contains(&event.class))
        .map(|event| (event, strikes.get(&event.id)))
        .filter(|(_, strike)| spans.is_empty() || strike.is_some_and(|s| spans.iter().any(|span| span.contains(s.at))))
        .collect();
    let medians = medians(chosen.iter().filter_map(|(_, strike)| *strike));
    let mut silent = 0_u32;
    // The hits that go to each strength: none, back to the measured one.
    let mut goes = BTreeMap::<Option<u8>, Vec<EventId>>::new();
    for (event, strike) in &chosen {
        let to = match (change, strike) {
            (StrengthChange::Measured, _) => None,
            (_, None) => {
                silent += 1;
                continue;
            }
            (StrengthChange::To { velocity }, _) => Some(velocity),
            (StrengthChange::By { velocity }, Some(strike)) => {
                Some((i32::from(strike.strength()) + i32::from(velocity)).clamp(1, 127) as u8)
            }
            (StrengthChange::Even { percent }, Some(strike)) => {
                let Some(median) = medians.get(&event.class).filter(|_| !event.has(Flag::Ghost)) else {
                    continue;
                };
                let now = f64::from(strike.strength());
                let to = rounded(now + (median - now) * percent / 100.0);
                if to == strike.strength() {
                    continue;
                }
                Some(to)
            }
        };
        if to != event.velocity {
            goes.entry(to).or_default().push(event.id.clone());
        }
    }
    let mut outcome = EditOutcome::default();
    outcome.report.events = chosen.len() as u32;
    let changed: usize = goes.values().map(Vec::len).sum();
    outcome.report.notes.push(said(changed));
    if silent > 0 {
        outcome.report.notes.push(format!(
            "{silent} left alone: they play no sample (in doubt, a bleed, a double, cut away, or a drum with no note)"
        ));
    }
    outcome.editing = goes
        .into_iter()
        .map(|(velocity, ids)| EditingAction::MarkEvents {
            id: group.id,
            ids,
            mark: EventMark {
                velocity,
                measured: velocity.is_none(),
                ..EventMark::default()
            },
        })
        .collect();
    Ok(outcome)
}

fn said(changed: usize) -> String {
    match changed {
        1 => "the strength of 1 hit changed".into(),
        _ => format!("the strength of {changed} hits changed"),
    }
}

/// How strong each drum's middle hit is, ghosts aside.
fn medians<'a>(strikes: impl Iterator<Item = &'a Strike<'a>>) -> BTreeMap<ClassLabel, f64> {
    let mut of = BTreeMap::<ClassLabel, Vec<u8>>::new();
    for strike in strikes.filter(|strike| !strike.event.has(Flag::Ghost)) {
        of.entry(strike.event.class.clone()).or_default().push(strike.strength());
    }
    of.into_iter()
        .map(|(class, mut hits)| {
            hits.sort_unstable();
            let (low, high) = (hits[(hits.len() - 1) / 2], hits[hits.len() / 2]);
            (class, (f64::from(low) + f64::from(high)) / 2.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditGroupId, EditRequest, Editing, Preset, Span};

    const G: EditGroupId = EditGroupId(1);

    /// Four kicks a second apart, soft to hard, a ghost and a bleed.
    fn song() -> Song {
        let mut group = EditGroup::new(G, "Drums", Preset::plain());
        let kick = ClassLabel::new("Kick");
        group.note_map.insert(kick.clone(), 36);
        for (id, at, peak, flag) in [
            ("a", 1.0, -30.0, None),
            ("b", 2.0, -12.0, None),
            ("c", 3.0, -18.0, None),
            ("d", 4.0, -6.0, None),
            ("ghost", 5.0, -28.0, Some(Flag::Ghost)),
            ("bleed", 6.0, -10.0, Some(Flag::Bleed)),
        ] {
            let mut event = Event::new(EventId::new(id), kick.clone(), at);
            event.peak_db = peak;
            event.flags.extend(flag);
            group.events.push(event);
        }
        Song {
            editing: Editing::from_groups([group]),
            ..Song::default()
        }
    }

    fn strengths(song: &Song) -> Vec<(alloc::string::String, u8)> {
        let group = song.editing.group(G).expect("the group");
        strikes(&song.playing(group), group)
            .iter()
            .map(|s| (s.event.id.0.clone(), s.strength()))
            .collect()
    }

    fn numbers(song: &Song) -> Vec<u8> {
        strengths(song).into_iter().map(|(_, n)| n).collect()
    }

    fn done(song: &Song, ids: &[&str], place: Where, change: StrengthChange) -> Song {
        let ids: Vec<EventId> = ids.iter().map(|id| EventId::new(*id)).collect();
        let request = EditRequest::SetStrength {
            group: G,
            ids: ids.clone(),
            place: place.clone(),
            classes: Vec::new(),
            change,
        };
        request.check(&song.editing).expect("allowed");
        let group = song.editing.group(G).expect("the group");
        let outcome = set(song, group, &ids, &place, &[], change).expect("worked out");
        let mut next = song.clone();
        for action in &outcome.editing {
            next.editing = next.editing.apply(action).expect("applied");
        }
        next
    }

    #[test]
    fn a_hit_is_set_raised_lowered_and_goes_back_to_the_measured_one() {
        let song = song();
        let was = numbers(&song);
        assert_eq!(was.len(), 5, "the bleed plays nothing");
        let set = done(&song, &["b"], Where::default(), StrengthChange::To { velocity: 40 });
        assert_eq!(numbers(&set)[1], 40);
        assert_eq!(numbers(&set)[2..], was[2..], "the others as they were");
        let up = done(&set, &["b"], Where::default(), StrengthChange::By { velocity: 15 });
        assert_eq!(numbers(&up)[1], 55);
        let down = done(&up, &["b"], Where::default(), StrengthChange::By { velocity: -200 });
        assert_eq!(numbers(&down)[1], 1, "never silent");
        let back = done(&down, &["b"], Where::default(), StrengthChange::Measured);
        assert_eq!(back.editing, song.editing);
    }

    #[test]
    fn a_range_is_evened_by_how_much_is_asked_and_a_ghost_left() {
        let song = song();
        let was = numbers(&song);
        let over = Where {
            spans: alloc::vec![Span { from: 0.5, to: 5.5 }],
            ..Where::default()
        };
        let half = numbers(&done(&song, &[], over.clone(), StrengthChange::Even { percent: 50.0 }));
        let spread = |n: &[u8]| n[..4].iter().max().expect("hits") - n[..4].iter().min().expect("hits");
        assert!(spread(&half).abs_diff(spread(&was) / 2) <= 1, "{was:?} {half:?}");
        assert_eq!(half[4], was[4], "the ghost");
        let same = numbers(&done(&song, &[], over, StrengthChange::Even { percent: 100.0 }));
        assert_eq!(spread(&same), 0, "{same:?}");
        let nothing = done(&song, &[], Where::default(), StrengthChange::Even { percent: 0.0 });
        assert_eq!(nothing.editing, song.editing);
        let outside = Where {
            spans: alloc::vec![Span { from: 1.5, to: 2.5 }],
            ..Where::default()
        };
        let one = numbers(&done(&song, &[], outside, StrengthChange::To { velocity: 9 }));
        assert_eq!((one[0], one[1], one[2]), (was[0], 9, was[2]), "only where it was asked");
    }

    #[test]
    fn what_isnt_a_strength_is_refused() {
        let song = song();
        let ask = |ids: &[&str], change| {
            EditRequest::SetStrength {
                group: G,
                ids: ids.iter().map(|id| EventId::new(*id)).collect(),
                place: Where::default(),
                classes: Vec::new(),
                change,
            }
            .check(&song.editing)
        };
        assert!(ask(&["a"], StrengthChange::To { velocity: 0 }).is_err());
        assert!(ask(&["a"], StrengthChange::To { velocity: 128 }).is_err());
        assert!(ask(&["a"], StrengthChange::Even { percent: 101.0 }).is_err());
        assert!(ask(&["a"], StrengthChange::Even { percent: f64::NAN }).is_err());
        assert!(ask(&["nobody"], StrengthChange::Measured).is_err());
        // One strength for a whole song is no doubt a hit forgotten.
        assert!(ask(&[], StrengthChange::To { velocity: 90 }).is_err());
        assert!(ask(&[], StrengthChange::Even { percent: 30.0 }).is_ok());
    }

    #[test]
    fn a_strength_is_kept_when_the_hit_is_found_again() {
        let song = done(&song(), &["b"], Where::default(), StrengthChange::To { velocity: 40 });
        let found = {
            let mut event = Event::new(EventId::new("new"), ClassLabel::new("Kick"), 2.003);
            event.peak_db = -11.0;
            event
        };
        let editing = song
            .editing
            .apply(&EditingAction::ReplaceFound {
                id: G,
                passes: None,
                span: None,
                classes: Vec::new(),
                events: alloc::vec![found],
            })
            .expect("found again");
        let event = &editing.group(G).expect("the group").events[0];
        assert_eq!((event.velocity, event.at), (Some(40), 2.003));
    }
}
