//! Leveling an edit group: each class's events brought toward one
//! another, as gain changes on its tracks (old `engine-edit/src/drum_level.rs`
//! at `6985ad98f`, its pure part, on the event leveler of
//! `vocal-leveling-dsp`).
//!
//! One gain an event, read off its level, set a few milliseconds before
//! its attack and held through its ring. A ghost, a bleed, or the quieter
//! of a pair or a grace note is no stroke: it rides under the event before
//! it. Each class's event is held up to the median of the [`LevelPreset::around`]
//! events nearest it (a quiet verse stays quieter), or with `whole_song`
//! to the class's median over everything.
//!
//! How hard each class is leveled is the preset's: its `consistency`
//! (the drums preset: kick 75 %, snare 60 %, toms 50 %, old
//! `dsp/src/level/drums.rs` `KICK`, `SNARE`, `TOM`) and the range in
//! [`LevelPreset`] (6 dB, the toms raised at most 4 dB).
//!
//! **Not ported:** leveling only inside some stretches splices the new
//! curve into the item's old one (old `editing::level::owned`/`splice`,
//! now in `quantize-dsp`); here a stretch narrows which events are counted
//! and leveled, and the caller splices.

use std::collections::BTreeMap;

use editing::{ClassLabel, Event, Flag, LevelChange, Preset, RideKind};
use track::TrackId;
use vocal_leveling_dsp::events::{Event as Leveled, Moved, Ride, moved, ride, target, target_at};

/// How a material is leveled, besides each class's consistency.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelPreset {
    /// The ride every class starts from; its `amount` is replaced by the
    /// class's consistency.
    pub base: Ride,
    /// Classes raised at most this much instead, dB.
    pub max_gain_db: BTreeMap<ClassLabel, f64>,
    /// The amount for a class the preset gives no consistency, 0..1.
    pub fallback_amount: f64,
    /// How many events around one its level is held up to.
    pub around: usize,
}

impl LevelPreset {
    /// The drums' (old `dsp/src/level/drums.rs`): a kick's ride (6 dB
    /// either way, 4 ms lead, 1 ms ramp, nothing under 0.1 dB), each tom
    /// raised at most 4 dB, anything unnamed leveled as a tom (half), held
    /// up to the 16 strokes around.
    #[must_use]
    pub fn drums() -> LevelPreset {
        let preset = edit_classes_dsp::presets::drums();
        LevelPreset {
            base: Ride {
                amount: 0.75,
                max_gain_db: 6.0,
                max_cut_db: 6.0,
                lead_s: 0.004,
                ramp_s: 0.001,
                least_db: 0.1,
            },
            max_gain_db: preset
                .classes
                .iter()
                .filter(|c| c.lane.as_ref().is_some_and(|l| l.as_str() == edit_classes_dsp::presets::TOMS))
                .map(|c| (c.label.clone(), 4.0))
                .collect(),
            fallback_amount: 0.5,
            around: 16,
        }
    }

    /// Any material's: the drums' numbers, no class set apart.
    #[must_use]
    pub fn plain() -> LevelPreset {
        LevelPreset {
            max_gain_db: BTreeMap::new(),
            ..LevelPreset::drums()
        }
    }

    /// The ride for `class`, turned by a hand's knobs (`consistency`
    /// percent, `range_db`).
    #[must_use]
    pub fn ride_for(&self, preset: &Preset, class: &ClassLabel, consistency: Option<f64>, range_db: Option<f64>) -> Ride {
        let amount = preset
            .class(class)
            .and_then(|c| c.consistency)
            .map_or(self.fallback_amount, |p| p / 100.0);
        let own = Ride {
            amount,
            max_gain_db: self.max_gain_db.get(class).copied().unwrap_or(self.base.max_gain_db),
            ..self.base
        };
        own.turned(consistency.map(|p| p / 100.0), range_db)
    }
}

/// `class`'s events in `events`, as the leveler reads them, by time: a
/// ghost, a bleed and the quieter of a pair or grace ride under the one
/// before.
#[must_use]
pub fn leveled(events: &[Event], class: &ClassLabel) -> Vec<Leveled> {
    let peaks: BTreeMap<&editing::EventId, f64> = events.iter().map(|e| (&e.id, e.peak_db)).collect();
    let mut out: Vec<Leveled> = events
        .iter()
        .filter(|e| &e.class == class)
        .map(|e| {
            let grace = e.ride.as_ref().is_some_and(|r| {
                matches!(r.kind, RideKind::Grace | RideKind::Pair) && peaks.get(&r.leader).is_some_and(|p| *p > e.peak_db)
            });
            Leveled {
                t_s: e.at,
                level_db: e.peak_db,
                rides: !(e.has(Flag::Ghost) || e.has(Flag::Bleed) || grace),
            }
        })
        .collect();
    out.sort_by(|a, b| a.t_s.total_cmp(&b.t_s));
    out
}

/// What leveling one class comes to: what it did, and the curve.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassLevel {
    pub class: ClassLabel,
    /// The class's median, dB.
    pub target_db: f64,
    pub moved: Moved,
    /// `(time, dB)` steps, project seconds, from 0 dB before the first.
    pub curve: Vec<(f64, f64)>,
}

/// Level `class`'s events: toward the median around each (or the whole
/// song's), `within` (when given) narrowing which are counted and ridden.
/// `None` when it has no event that rides there.
#[must_use]
pub fn level_class(
    events: &[Event],
    class: &ClassLabel,
    ride_with: &Ride,
    around: usize,
    whole_song: bool,
    within: &[(f64, f64)],
) -> Option<ClassLevel> {
    let all = leveled(events, class);
    let whole = target(&all)?;
    let target_of = |t: f64| {
        if whole_song {
            whole
        } else {
            target_at(&all, t, around).unwrap_or(whole)
        }
    };
    let counted: Vec<Leveled> = if within.is_empty() {
        all.clone()
    } else {
        all.iter()
            .filter(|e| within.iter().any(|(a, b)| e.t_s >= *a && e.t_s < *b))
            .copied()
            .collect()
    };
    if !counted.iter().any(|e| e.rides) {
        return None;
    }
    let said = moved(&counted, target_of, ride_with);
    let curve = ride(&counted, target_of, ride_with).into_iter().map(|p| (p.t_s, p.db)).collect();
    Some(ClassLevel {
        class: class.clone(),
        target_db: whole,
        moved: said,
        curve,
    })
}

/// A curve as gain changes on `track`: each step held until the next,
/// the last until `till`.
#[must_use]
pub fn changes(track: TrackId, curve: &[(f64, f64)], till: f64) -> Vec<LevelChange> {
    curve
        .iter()
        .enumerate()
        .map(|(i, &(at, db))| {
            let next = curve.get(i + 1).map_or(till, |n| n.0);
            LevelChange {
                track,
                at,
                length: (next - at).max(0.0),
                db,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use edit_classes_dsp::presets::drums;
    use editing::{ClassSpec, EventId};

    use super::*;

    fn event(class: &str, at: f64, peak_db: f64) -> Event {
        let mut e = Event::new(EventId::new(format!("{class}{at}")), ClassLabel::new(class), at);
        e.peak_db = peak_db;
        e
    }

    /// The drums preset gives old `ride_of`'s rides: a kick 0.75, a snare
    /// 0.6, a tom 0.5 raised at most 4 dB; a hand's knobs turn them.
    #[test]
    fn the_drum_rides_are_the_old_ones() {
        let (p, l) = (drums(), LevelPreset::drums());
        let kick = l.ride_for(&p, &ClassLabel::new("Kick"), None, None);
        assert_eq!(
            (kick.amount, kick.max_gain_db, kick.max_cut_db, kick.lead_s),
            (0.75, 6.0, 6.0, 0.004)
        );
        assert!((l.ride_for(&p, &ClassLabel::new("Snare"), None, None).amount - 0.6).abs() < 1e-12);
        let tom = l.ride_for(&p, &ClassLabel::new("Tom 2"), None, None);
        assert_eq!((tom.amount, tom.max_gain_db), (0.5, 4.0));
        let turned = l.ride_for(&p, &ClassLabel::new("Kick"), Some(100.0), Some(9.0));
        assert_eq!((turned.amount, turned.max_gain_db, turned.max_cut_db), (1.0, 9.0, 9.0));
    }

    /// A kick a few dB under its neighbours comes up by three quarters of
    /// the way, a few ms before its attack; a ghost snare rides under.
    #[test]
    fn a_quiet_kick_comes_up_and_a_ghost_stays_a_ghost() {
        let (p, l) = (drums(), LevelPreset::drums());
        let mut events = vec![event("Kick", 1.0, -10.0), event("Kick", 2.0, -14.0), event("Kick", 3.0, -10.0)];
        let ride_with = l.ride_for(&p, &ClassLabel::new("Kick"), None, None);
        let done = level_class(&events, &ClassLabel::new("Kick"), &ride_with, l.around, true, &[]).expect("leveled");
        assert_eq!(done.target_db, -10.0);
        assert_eq!((done.moved.riding, done.moved.raised, done.moved.lowered), (3, 1, 0));
        assert!((done.moved.most_db - 3.0).abs() < 1e-9);
        let up = done.curve.iter().find(|(_, db)| *db > 0.0).expect("a step up");
        assert!((up.0 - 1.996).abs() < 1e-9 && (up.1 - 3.0).abs() < 1e-9, "{up:?}");
        let gains = changes(TrackId(4), &done.curve, 4.0);
        assert_eq!(gains.last().map(|g| g.at + g.length), Some(4.0));
        // A ghost is no stroke.
        let mut ghost = event("Snare", 1.5, -40.0);
        ghost.flags.insert(Flag::Ghost);
        events.push(ghost);
        let snare = l.ride_for(&p, &ClassLabel::new("Snare"), None, None);
        assert!(level_class(&events, &ClassLabel::new("Snare"), &snare, l.around, true, &[]).is_none());
    }

    /// Two click tracks' class, no drum word: leveled by its own consistency.
    #[test]
    fn clicks_are_leveled_by_their_own_consistency() {
        let preset = Preset {
            name: "clicks".into(),
            classes: vec![ClassSpec {
                consistency: Some(100.0),
                ..ClassSpec::new("Click")
            }],
            ..Preset::default()
        };
        let l = LevelPreset::plain();
        let click = ClassLabel::new("Click");
        let ride_with = l.ride_for(&preset, &click, None, None);
        assert_eq!(ride_with.amount, 1.0);
        let events = [event("Click", 0.5, -6.0), event("Click", 1.0, -9.0), event("Click", 1.5, -6.0)];
        let done = level_class(&events, &click, &ride_with, l.around, false, &[]).expect("leveled");
        assert!((done.moved.most_db - 3.0).abs() < 1e-9, "brought all the way");
        // Narrowed to a stretch with none in it: nothing.
        assert!(level_class(&events, &click, &ride_with, l.around, false, &[(5.0, 6.0)]).is_none());
    }
}
