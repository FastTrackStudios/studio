//! Where a quantize sends each event: moment by moment (the events struck
//! together, within the solve's 15 ms), the moment's lead (the settings'
//! lead class, else its loudest, of those that have a line) put on its
//! line and the rest moved with it. Which line: the settings in force
//! there (a plan step's, else the request's over the group's), a grid
//! zone's own grid, the tempo map's beats, the section's own groove. A
//! protect zone is never moved; a fill zone as the settings' `fills` say.
//! A class to lock runs its events each to the line after the last
//! (`quantize-dsp`'s `lock_in_order`).

use std::collections::{BTreeMap, BTreeSet};

use editing::{
    ClassLabel, EditGroup, Event, Fills, Origin, PlanStep, RequestError, Settings, Song, Span, Target, Where, ZoneKind, settings::Patch,
};
use quantize_dsp::quantize::lock_in_order;
use slip_dsp::solve::Stroke;

use crate::{
    cut::Base,
    lines::{Lines, counted_anew, line_in_bar, step, straight},
    written,
};
use time::{Beats, Seconds};

/// Events this close as they play are one moment (the solve's merge), s.
const MOMENT: f64 = 0.015;

/// What a quantize asks.
pub struct Asked<'a> {
    pub place: &'a Where,
    pub patch: &'a Patch,
    pub lock: Option<&'a ClassLabel>,
    pub plan: &'a [PlanStep],
    /// What it is laid over.
    pub base: Base,
    /// Hand placements put back where the hand put them.
    pub keep_manual: bool,
    pub lines: &'a Lines,
}

impl Asked<'_> {
    /// Whether `event` stays where it plays: locked, or put there by a hand
    /// and only reached because the whole song or a section is (a stretch
    /// picked out, by a step of the plan too, is quantized with what a hand
    /// placed in it).
    #[must_use]
    pub fn leaves(&self, song: &Song, event: &Event) -> bool {
        let picked = || {
            let steps = self.plan.iter().map(|step| &step.place);
            steps
                .chain([self.place])
                .any(|place| by_hand(song, place).any(|span| span.contains(event.at)))
        };
        self.base == Base::Now && (event.origin == Origin::Approved || (event.placed.is_some() && !picked()))
    }
}

/// What a quantize comes to: event id → where it should play, and what a
/// person should know.
pub struct Targets {
    /// The ordered fit to restore if a reference would reverse two hits.
    pub fallback: BTreeMap<String, f64>,
    pub targets: BTreeMap<String, f64>,
    /// What isn't to move for anything ([`Asked::leaves`]).
    pub staying: BTreeSet<String>,
    pub notes: Vec<String>,
}

fn inside(spans: &[Span], at: f64) -> bool {
    spans.iter().any(|s| s.contains(at))
}

/// Whether `at` is on a beat of the song: put there by the grid, not by
/// chance beside it.
fn on_a_beat(song: &Song, at: f64) -> bool {
    let into = song.tempo.bar_at(Seconds(at)).fraction;
    at.is_finite() && into.min(1.0 - into) < 1e-5
}

/// `at`, three quarters of a thirty-second early.
fn early(song: &Song, at: f64) -> f64 {
    at - written::sixteenth(song, at) * 0.375
}

/// The stretches of `place` picked by hand: one from a beat to a beat is
/// those beats as they were played.
fn by_hand<'a>(song: &'a Song, place: &'a Where) -> impl Iterator<Item = Span> + 'a {
    place.spans.iter().map(|span| {
        if on_a_beat(song, span.from) && on_a_beat(song, span.to) {
            Span {
                from: early(song, span.from),
                to: early(song, span.to),
            }
        } else {
            *span
        }
    })
}

/// The stretches of `place`. A section starts three quarters of a
/// thirty-second early and ends so: its first hit played ahead of the line
/// is its own and the next one's isn't, and a roll's last stroke stays on
/// its side. So does a stretch picked by hand from a beat to a beat.
pub(crate) fn reached_by(song: &Song, place: &Where) -> Result<Vec<Span>, RequestError> {
    let sections = Where {
        spans: Vec::new(),
        ..place.clone()
    };
    let named = song.spans(&sections)?.into_iter().map(|section| Span {
        from: early(song, section.from),
        to: early(song, section.to),
    });
    Ok(by_hand(song, place).chain(named).collect())
}

/// The stretches `asked` reaches, its plan's steps' among them; none:
/// everywhere.
///
/// # Errors
///
/// A section the song hasn't.
pub fn reach(song: &Song, asked: &Asked<'_>) -> Result<Option<Vec<Span>>, RequestError> {
    if asked.place.is_everywhere() {
        return Ok(None);
    }
    let mut spans = reached_by(song, asked.place)?;
    for step in asked.plan {
        spans.extend(reached_by(song, &step.place)?);
    }
    Ok(Some(spans))
}

/// Every event's target.
///
/// # Errors
///
/// A section the song hasn't.
pub fn targets(song: &Song, group: &EditGroup, strokes: &[Stroke], asked: &Asked<'_>) -> Result<Targets, RequestError> {
    let base = group.settings.with(asked.patch);
    let everywhere = asked.place.is_everywhere();
    let spans = reached_by(song, asked.place)?;
    let steps: Vec<(Vec<Span>, Settings, Option<ClassLabel>)> = asked
        .plan
        .iter()
        .map(|step| Ok((reached_by(song, &step.place)?, base.with(&step.settings), step.lock.clone())))
        .collect::<Result<_, RequestError>>()?;
    let mut by_now: Vec<&Stroke> = strokes.iter().collect();
    by_now.sort_by(|a, b| a.now.total_cmp(&b.now));
    let mut moments: Vec<Vec<&Stroke>> = Vec::new();
    for s in by_now {
        match moments.last_mut() {
            Some(m) if s.now - m[0].now <= MOMENT => m.push(s),
            _ => moments.push(vec![s]),
        }
    }
    // The lock class's lines, each the line after the last.
    let lock_lines = locked(song, group, strokes, asked, &steps, &base);
    let mut out = Targets {
        fallback: BTreeMap::new(),
        targets: BTreeMap::new(),
        // One that stays keeps what it rides where it is, or it would go along.
        staying: group
            .events
            .iter()
            .filter(|e| asked.leaves(song, e))
            .flat_map(|e| [Some(&e.id), e.ride.as_ref().map(|ride| &ride.leader)])
            .flatten()
            .map(|id| id.0.clone())
            .collect(),
        notes: Vec::new(),
    };
    let by_id: BTreeMap<&str, &Event> = group.events.iter().map(|e| (e.id.0.as_str(), e)).collect();
    let event = |id: &str| by_id.get(id).copied();
    let mut left = 0;
    for moment in moments {
        // Started again, what a hand placed goes back there whatever is over
        // it, and what was struck with it goes along.
        let by_hand = moment
            .iter()
            .filter(|_| asked.keep_manual)
            .filter_map(|s| Some((*s, event(&s.id)?.placed?)))
            .max_by(|(a, _), (b, _)| a.peak_db.total_cmp(&b.peak_db));
        if let Some((lead, placed)) = by_hand {
            let by = placed - lead.now;
            out.targets.extend(moment.iter().map(|s| (s.id.clone(), s.now + by)));
            continue;
        }
        let lead_class = moment
            .iter()
            .find(|s| lock_lines.contains_key(&s.id))
            .map(|s| ClassLabel::new(s.class.clone()));
        let lead = moment
            .iter()
            .copied()
            .find(|s| lead_class.as_ref().is_some_and(|c| c.0 == s.class))
            .or_else(|| moment.iter().copied().find(|s| base.lead.as_ref().is_some_and(|c| c.0 == s.class)))
            .or_else(|| moment.iter().copied().max_by(|a, b| a.peak_db.total_cmp(&b.peak_db)))
            .expect("a moment has an event");
        let at = lead.recorded;
        let step = steps.iter().find(|(spans, _, _)| inside(spans, at));
        let settings = match step {
            Some((_, settings, _)) => settings.clone(),
            None if everywhere || inside(&spans, at) => base.clone(),
            None => continue,
        };
        let zone = group.zone_over(at);
        let in_fill = zone.is_some_and(|z| z.kind == ZoneKind::Fill);
        match (zone.map(|z| z.kind), settings.fills) {
            (Some(ZoneKind::Protect), _) | (Some(ZoneKind::Fill), Fills::Skip) => continue,
            (_, Fills::Only) if !in_fill => continue,
            _ => {}
        }
        if moment.iter().any(|s| out.staying.contains(&s.id)) {
            left += moment.len();
            continue;
        }
        let grid = zone
            .filter(|z| z.kind == ZoneKind::Grid)
            .and_then(|z| z.grid)
            .unwrap_or(settings.grid);
        let line = |s: &Stroke| event(&s.id).and_then(|e| asked.lines.of(song, &settings, grid, e));
        let pattern = asked.lines.pattern(&settings);
        let in_slot = |s: &Stroke| event(&s.id).is_some_and(|e| pattern.is_some_and(|p| p.line(e).is_some()));
        // What says where the moment goes: to the groove, a slot; else a line.
        let leads = |s: &Stroke| if pattern.is_some() { in_slot(s) } else { line(s).is_some() };
        // The loudest may have no line of its own (it rides a quieter drum
        // struck with it, has no written note, or is in no slot): the
        // loudest that has.
        let lead = if lock_lines.contains_key(&lead.id) || leads(lead) {
            lead
        } else {
            moment
                .iter()
                .copied()
                .filter(|s| leads(s))
                .max_by(|a, b| a.peak_db.total_cmp(&b.peak_db))
                .unwrap_or(lead)
        };
        let at = lead.recorded;
        let goes = if let Some(locked) = lock_lines.get(&lead.id) {
            *locked
        } else {
            let Some(line) = line(lead) else {
                // No written note near: the player's own, left as played.
                continue;
            };
            let near = (line - at).abs() * 1000.0 <= settings.sure_ms;
            let sure = match settings.target {
                Target::Grid | Target::Reference | Target::Planned | Target::Follow(_) => true,
                Target::Guided => near,
                Target::Pattern => near || in_slot(lead),
            };
            // A stretch with no groove, said once.
            if let Some(why) = event(&lead.id).and_then(|e| pattern?.why_guided(e))
                && !out.notes.iter().any(|note| note == why)
            {
                out.notes.push(why.to_string());
            }
            if !sure {
                out.notes.push(format!(
                    "{} at {at:.3} s is {:.1} ms off its line: left, to be listened to",
                    lead.id,
                    (line - at) * 1000.0
                ));
                continue;
            }
            at + settings.strength.clamp(0.0, 1.0) * (line - at)
        };
        if (goes - lead.now).abs() * 1000.0 <= settings.tolerance_ms {
            continue;
        }
        let by = goes - lead.now;
        for s in &moment {
            if matches!(settings.target, Target::Follow(_))
                && !lock_lines.contains_key(&lead.id)
                && let Some(original) = asked.lines.planned.as_ref().and_then(|p| p.targets.get(&lead.id))
            {
                let planned = at + settings.strength.clamp(0., 1.) * (original - at);
                if (planned - goes).abs() > 0.00001 {
                    out.fallback.insert(s.id.clone(), s.now + planned - lead.now);
                }
            }
            out.targets.insert(s.id.clone(), s.now + by);
        }
    }
    if left > 0 {
        out.notes
            .push(format!("{left} hits locked or placed by hand: left where they play"));
    }
    Ok(out)
}

/// The lock class's events (a plan step's, else the request's), each to
/// the line after the last: event id → its line.
fn locked(
    song: &Song,
    group: &EditGroup,
    strokes: &[Stroke],
    asked: &Asked<'_>,
    steps: &[(Vec<Span>, Settings, Option<ClassLabel>)],
    base: &Settings,
) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    let mut runs: Vec<(Option<&[Span]>, &ClassLabel, u32)> = steps
        .iter()
        .filter_map(|(spans, settings, lock)| Some((Some(spans.as_slice()), lock.as_ref()?, settings.grid)))
        .collect();
    if let Some(class) = asked.lock {
        runs.push((None, class, base.grid));
    }
    for (spans, class, grid) in runs {
        let mut run: Vec<&Stroke> = strokes
            .iter()
            .filter(|s| s.class == class.0 && spans.is_none_or(|spans| inside(spans, s.recorded)))
            .filter(|s| {
                !group
                    .zones
                    .iter()
                    .any(|z| z.holds() && z.kind == ZoneKind::Protect && z.start <= s.recorded && s.recorded < z.end)
            })
            .collect();
        run.sort_by(|a, b| a.recorded.total_cmp(&b.recorded));
        let beats: Vec<f64> = run.iter().map(|s| song.tempo.beats_at(Seconds(s.recorded)).0).collect();
        let step = step(grid);
        // Lines are counted on from a run's first: anew where a bar starts
        // off the lines of the one before.
        let mut lines = Vec::with_capacity(beats.len());
        let mut left = beats.as_slice();
        for start in counted_anew(song, step, &beats) {
            let (before, after) = left.split_at(left.partition_point(|b| *b < start - step / 2.0));
            lines.extend(lock_in_order(before, step, |b| line_in_bar(song, step, b)));
            left = after;
        }
        lines.extend(lock_in_order(left, step, |b| line_in_bar(song, step, b)));
        for (s, (_, line)) in run.iter().zip(lines) {
            out.insert(s.id.clone(), song.tempo.seconds_at(Beats(line)).0);
        }
    }
    out
}

/// The nearest line of a thirty-second or a sixteenth triplet within
/// 12 ms of `at` (old `HITS_PLACE`'s snap), else `at`.
#[must_use]
pub fn snap(song: &Song, at: f64) -> f64 {
    [32, 24]
        .into_iter()
        .map(|grid| straight(song, grid, at))
        .filter(|l| (l - at).abs() <= 0.012)
        .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
        .unwrap_or(at)
}
