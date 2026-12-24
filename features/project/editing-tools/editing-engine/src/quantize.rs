//! Where a quantize sends each event: moment by moment (the events struck
//! together, within the solve's 15 ms), the moment's lead (the settings'
//! lead class, else its loudest, of those that have a line) put on its
//! line and the rest moved with it. Which line: the settings in force
//! there (a plan step's, else the request's over the group's), a grid
//! zone's own grid, the tempo map's beats, the section's own groove. A
//! protect zone is never moved; a fill zone as the settings' `fills` say.
//! A class to lock runs its events each to the line after the last
//! (`quantize-dsp`'s `lock_in_order`).

use std::collections::BTreeMap;

use editing::{ClassLabel, EditGroup, Fills, PlanStep, RequestError, Settings, Song, Span, Target, Where, ZoneKind, settings::Patch};
use slip_dsp::solve::Stroke;

use crate::lines::{Lines, step, straight};
use time::{Beats, Seconds};

/// Events this close as they play are one moment (the solve's merge), s.
const MOMENT: f64 = 0.015;

/// What a quantize asks.
pub struct Asked<'a> {
    pub place: &'a Where,
    pub patch: &'a Patch,
    pub lock: Option<&'a ClassLabel>,
    pub plan: &'a [PlanStep],
    /// Hand placements put back where the hand put them.
    pub keep_manual: bool,
    pub lines: &'a Lines,
}

/// What a quantize comes to: event id → where it should play, and what a
/// person should know.
pub struct Targets {
    pub targets: BTreeMap<String, f64>,
    pub notes: Vec<String>,
}

fn inside(spans: &[Span], at: f64) -> bool {
    spans.iter().any(|s| s.contains(at))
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
    let mut spans = song.spans(asked.place)?;
    for step in asked.plan {
        spans.extend(song.spans(&step.place)?);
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
    let spans = song.spans(asked.place)?;
    let steps: Vec<(Vec<Span>, Settings, Option<ClassLabel>)> = asked
        .plan
        .iter()
        .map(|step| Ok((song.spans(&step.place)?, base.with(&step.settings), step.lock.clone())))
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
        targets: BTreeMap::new(),
        notes: Vec::new(),
    };
    let event = |id: &str| group.events.iter().find(|e| e.id.0 == id);
    for moment in moments {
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
        let zone = group.zones.iter().find(|z| z.holds() && z.start <= at && at < z.end);
        let in_fill = zone.is_some_and(|z| z.kind == ZoneKind::Fill);
        match (zone.map(|z| z.kind), settings.fills) {
            (Some(ZoneKind::Protect), _) | (Some(ZoneKind::Fill), Fills::Skip) => continue,
            (_, Fills::Only) if !in_fill => continue,
            _ => {}
        }
        let grid = zone
            .filter(|z| z.kind == ZoneKind::Grid)
            .and_then(|z| z.grid)
            .unwrap_or(settings.grid);
        let line = |s: &Stroke| event(&s.id).and_then(|e| asked.lines.of(song, &settings, grid, e));
        let hand = event(&lead.id).and_then(|e| e.placed).filter(|_| asked.keep_manual);
        let pattern = asked.lines.pattern(&settings);
        let in_slot = |s: &Stroke| event(&s.id).is_some_and(|e| pattern.is_some_and(|p| p.line(e).is_some()));
        // What says where the moment goes: to the groove, a slot; else a line.
        let leads = |s: &Stroke| if pattern.is_some() { in_slot(s) } else { line(s).is_some() };
        // The loudest may have no line of its own (it rides a quieter drum
        // struck with it, has no written note, or is in no slot): the
        // loudest that has.
        let lead = if hand.is_some() || lock_lines.contains_key(&lead.id) || leads(lead) {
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
        let goes = if let Some(placed) = hand {
            placed
        } else if let Some(locked) = lock_lines.get(&lead.id) {
            *locked
        } else {
            let Some(line) = line(lead) else {
                // No written note near: the player's own, left as played.
                continue;
            };
            let near = (line - at).abs() * 1000.0 <= settings.sure_ms;
            let sure = match settings.target {
                Target::Grid | Target::Reference | Target::Planned => true,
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
        if (goes - lead.now).abs() * 1000.0 <= settings.tolerance_ms && hand.is_none() {
            continue;
        }
        let by = goes - lead.now;
        for s in &moment {
            out.targets.insert(s.id.clone(), s.now + by);
        }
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
        for (s, (_, line)) in run
            .iter()
            .zip(quantize_dsp::quantize::lock_in_order(&beats, step, |b| (b / step).round() * step))
        {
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
