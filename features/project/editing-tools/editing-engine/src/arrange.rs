//! Editing items by hand, the edits that listen first: levels, notes,
//! silence, breaths, and a part tightened to the drums or a lead. What is
//! found comes from `vocal-cleanup-dsp` and `part-tightening-dsp`; what it
//! comes to is item actions through [`Edited`], as every other item edit.
//!
//! Items that are edited together (a guitar's amp and its DI) are heard
//! once, by the one named, and cut alike.

use std::collections::BTreeMap;

use item::{Fade, FadeEnd, FadeShape, Item, ItemAction, ItemId, StretchMarker};
use item_editing::{
    Against, ArrangeError, ArrangeQuery, ArrangeRequest, Edited, Measure, Method, On, Outcome, Spot, Tight, Treat, from_db, gain_of, plan,
    plays, reached,
};
use media::MediaStoreRef;
use part_tightening_dsp as tightening;
use project::ProjectState;
use time::{Beats, Seconds};
use track::TrackId;
use vocal_cleanup_dsp::{self as cleanup, Found, Kind};

use crate::EditingEngine;
use crate::audio::{Heard, hear};

/// How far before an attack it's cut.
const BEFORE_ATTACK: f64 = 0.002;
/// The crossfade at each end of a sound turned down.
const TURNED: f64 = 0.010;
const CLICK_TURNED: f64 = 0.002;
/// How much is heard at a time looking for the next attack.
const LOOK: f64 = 6.0;

/// Items cut alike: the one that's heard, and all of them.
struct Together {
    heard: Item,
    items: Vec<Item>,
}

/// `items` by what's edited together: one item group, or one edit group's
/// tracks, over the same stretch.
fn together(project: &ProjectState, on: &On, items: Vec<Item>) -> Vec<Together> {
    let ms = |t: f64| (t * 1_000.0).round() as i64;
    let mut sets: BTreeMap<(i64, i64, u8, u64), Vec<Item>> = BTreeMap::new();
    for item in items {
        let (kind, which) = match (item.group, project.editing.group_of(item.track)) {
            (Some(group), _) => (0, u64::from(group)),
            (None, Some(group)) => (1, group.id.0.into()),
            (None, None) => (2, item.id.0),
        };
        sets.entry((ms(item.position), ms(item.end()), kind, which)).or_default().push(item);
    }
    let named = |item: &Item| on.items.contains(&item.id) || on.tracks.contains(&item.track);
    sets.into_values()
        .map(|items| {
            let heard = items.iter().find(|item| named(item)).unwrap_or(&items[0]).clone();
            Together { heard, items }
        })
        .collect()
}

fn is_audio(item: &Item) -> bool {
    editing::service::source_of(item).is_some()
}

/// An item as recorded: at unity, its fades and mute aside.
fn as_recorded(item: &Item) -> Item {
    let mut item = Item {
        fade_in: Fade::NONE,
        fade_out: Fade::NONE,
        muted: false,
        ..item.clone()
    };
    item.data.insert("gain".into(), item::KindValue::Number(1.0));
    item
}

fn listen(media: &MediaStoreRef, items: &[Item], span: (f64, f64)) -> Result<Heard, ArrangeError> {
    hear(media, items, span).map_err(|why| ArrangeError::Media { why: why.to_string() })
}

fn whole(media: &MediaStoreRef, item: &Item) -> Result<Heard, ArrangeError> {
    listen(media, &[as_recorded(item)], (item.position, item.end()))
}

fn spot(track: TrackId, what: &str, (start, end): (f64, f64), sure: f64) -> Spot {
    Spot {
        track,
        what: what.into(),
        start,
        end,
        to: None,
        sure,
        db: None,
    }
}

fn nothing(why: &str) -> ArrangeError {
    ArrangeError::NothingToDo { why: why.into() }
}

impl EditingEngine {
    /// What `request` comes to against `project`: any edit of items, the
    /// ones that listen included.
    ///
    /// # Errors
    /// As [`plan`]; a recording that couldn't be read.
    #[tracing::instrument(skip_all, name = "edit.arrange", fields(changed = tracing::field::Empty, spots = tracing::field::Empty))]
    pub fn arrange(&self, project: &ProjectState, request: &ArrangeRequest) -> Result<Outcome, ArrangeError> {
        if !request.listens() {
            return plan(project, request);
        }
        let on = match request {
            ArrangeRequest::NormalizeItems { on, .. }
            | ArrangeRequest::SplitAtAttacks { on, .. }
            | ArrangeRequest::StripSilence { on, .. }
            | ArrangeRequest::CleanUp { on, .. }
            | ArrangeRequest::Tighten { on, .. } => on,
            _ => return plan(project, request),
        };
        let items: Vec<Item> = reached(project, on)?.into_iter().filter(is_audio).collect();
        let sets = together(project, on, items);
        let mut edited = Edited::new(project);
        let to = &mut edited;
        match request {
            ArrangeRequest::NormalizeItems { db, by, together, .. } => self.normalize(to, &sets, *db, *by, *together)?,
            ArrangeRequest::SplitAtAttacks { sensitivity, .. } => self.split_at_attacks(to, on, &sets, *sensitivity)?,
            ArrangeRequest::StripSilence {
                threshold_db,
                least_silence,
                before,
                after,
                fade,
                ..
            } => {
                let settings = cleanup::Settings {
                    threshold_db: *threshold_db,
                    least_silence: *least_silence,
                    before: *before,
                    after: *after,
                    ..cleanup::Settings::default()
                };
                self.strip(to, on, &sets, &settings, *fade)?;
            }
            ArrangeRequest::CleanUp {
                breaths,
                clicks,
                noise,
                sensitivity,
                leave,
                ..
            } => {
                let settings = cleanup::Settings {
                    breath_sensitivity: *sensitivity,
                    click_sensitivity: *sensitivity,
                    ..cleanup::Settings::default()
                };
                self.clean_up(to, on, &sets, &settings, (*breaths, *clicks, *noise), leave)?;
            }
            ArrangeRequest::Tighten {
                to: against,
                method,
                strength,
                window,
                sensitivity,
                leave,
                ..
            } => {
                let settings = tightening::Settings {
                    strength: strength.clamp(0.0, 1.0),
                    window: window.max(0.0),
                    // What's cut is played, what's stretched is sung.
                    material: match method {
                        Method::Slice => tightening::Material::HarmonicInstrument,
                        Method::Stretch => tightening::Material::DoubleTrack,
                    },
                    ..tightening::Settings::default()
                };
                self.tighten(project, to, on, &sets, against, *method, &settings, (*sensitivity, leave))?;
            }
            _ => {}
        }
        let outcome = edited.outcome();
        let span = tracing::Span::current();
        span.record("changed", outcome.report.changed);
        span.record("spots", outcome.report.spots.len());
        Ok(outcome)
    }

    /// What `query` reads.
    ///
    /// # Errors
    /// As [`EditingEngine::arrange`].
    pub fn arrange_read(&self, project: &ProjectState, query: &ArrangeQuery) -> Result<serde_json::Value, ArrangeError> {
        match query {
            ArrangeQuery::PreviewEdit { request } => {
                let report = self.arrange(project, request)?.report;
                Ok(serde_json::to_value(report).expect("our own values serialize"))
            }
            ArrangeQuery::NextAttack { tracks, at, back } => {
                Ok(serde_json::json!({ "at": self.next_attack(project, tracks, *at, *back)? }))
            }
        }
    }

    fn normalize(&self, to: &mut Edited, sets: &[Together], target: f64, by: Measure, all: bool) -> Result<(), ArrangeError> {
        let mut levels = Vec::new();
        for set in sets {
            let heard = whole(&self.media, &set.heard)?;
            levels.push(match by {
                Measure::Peak => heard.samples.iter().fold(0.0_f64, |peak, s| peak.max(f64::from(s.abs()))),
                Measure::Average => average(&heard),
            });
        }
        let loudest = levels.iter().copied().fold(0.0, f64::max);
        if loudest <= 0.0 {
            return Err(nothing("nothing sounds there"));
        }
        for (set, level) in sets.iter().zip(levels) {
            let level = if all { loudest } else { level };
            if level <= 0.0 {
                to.leave(set.heard.id, "it's silent");
                continue;
            }
            // Those edited together keep their balance: all by what the one heard needs.
            let change = if all {
                from_db(target) / level
            } else {
                from_db(target) / level / gain_of(&set.heard)
            };
            for item in &set.items {
                let gain = if all { change } else { gain_of(item) * change };
                to.gain(item.id, gain, None)?;
            }
        }
        Ok(())
    }

    fn split_at_attacks(&self, to: &mut Edited, on: &On, sets: &[Together], sensitivity: f64) -> Result<(), ArrangeError> {
        let (from, until) = on.span();
        for set in sets {
            let heard = whole(&self.media, &set.heard)?;
            let at: Vec<f64> = cleanup::attacks(&heard.samples, heard.rate, sensitivity)
                .into_iter()
                .map(|attack| {
                    (
                        attack,
                        set.heard.position
                            + cleanup::zero_near(&heard.samples, heard.rate, (attack - BEFORE_ATTACK).max(0.0), BEFORE_ATTACK / 2.0),
                    )
                })
                .map(|(attack, cut)| (set.heard.position + attack, cut))
                .filter(|(attack, _)| (from..until).contains(attack))
                .map(|(attack, cut)| {
                    to.report.spots.push(spot(set.heard.track, "attack", (attack, attack), 1.0));
                    cut
                })
                .collect();
            item_editing::cut(to, &set.items, &at)?;
        }
        if to.actions.is_empty() {
            Err(nothing("no note or word starts inside them"))
        } else {
            Ok(())
        }
    }

    fn strip(&self, to: &mut Edited, on: &On, sets: &[Together], settings: &cleanup::Settings, fade: f64) -> Result<(), ArrangeError> {
        let (from, until) = on.span();
        for set in sets {
            let heard = whole(&self.media, &set.heard)?;
            let (start, end) = (set.heard.position, set.heard.end());
            let mut quiet = Vec::new();
            let mut last = start;
            for (a, b) in cleanup::sounding(&heard.samples, heard.rate, settings) {
                quiet.push((last, start + a));
                last = start + b;
            }
            quiet.push((last, end));
            let quiet: Vec<(f64, f64)> = quiet
                .into_iter()
                .map(|(a, b)| (a.max(from), b.min(until)))
                .filter(|(a, b)| b - a > 0.005)
                .collect();
            for span in &quiet {
                to.report.spots.push(spot(set.heard.track, "silence", *span, 1.0));
            }
            take_out(to, &set.items, &quiet, fade)?;
        }
        if to.actions.is_empty() {
            Err(nothing("there's no silence that long in them"))
        } else {
            Ok(())
        }
    }

    fn clean_up(
        &self,
        to: &mut Edited,
        on: &On,
        sets: &[Together],
        settings: &cleanup::Settings,
        treat: (Treat, Treat, Treat),
        leave: &[f64],
    ) -> Result<(), ArrangeError> {
        let (from, until) = on.span();
        let (breaths, clicks, noise) = treat;
        // Asked to do nothing with any of them: they're only shown.
        let only_shown = [breaths, clicks, noise].iter().all(|treat| *treat == Treat::Keep);
        for set in sets {
            let heard = whole(&self.media, &set.heard)?;
            let start = set.heard.position;
            let mut cut = Vec::new();
            let mut lower = Vec::new();
            for Found {
                kind,
                start: a,
                end: b,
                peak_db,
                sure,
            } in cleanup::between_phrases(&heard.samples, heard.rate, settings)
            {
                let (what, treat, joins) = match kind {
                    Kind::Breath => ("breath", breaths, TURNED),
                    Kind::Click => ("click", clicks, CLICK_TURNED),
                    Kind::Noise => ("noise", noise, TURNED),
                    Kind::Silence => continue,
                };
                let (a, b) = (start + a, start + b);
                if a < from || b > until || (treat == Treat::Keep && !only_shown) || leave.iter().any(|at| (a..=b).contains(at)) {
                    continue;
                }
                to.report.spots.push(Spot {
                    db: Some(peak_db),
                    ..spot(set.heard.track, what, (a, b), sure)
                });
                match treat {
                    Treat::Keep => {}
                    Treat::Cut => cut.push((a, b)),
                    Treat::Lower(db) => lower.push((what, (a, b), db.abs(), joins)),
                }
            }
            for item in &set.items {
                turn_down(to, item, &lower)?;
            }
            // What was turned down cut the items up: the cuts are made in the pieces.
            let ids: Vec<Item> = pieces_of(to, &set.items);
            take_out(to, &ids, &cut, 0.005)?;
        }
        if to.report.spots.is_empty() {
            Err(nothing("no breath, click or noise was found between the phrases"))
        } else {
            Ok(())
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the request's own fields, handed on")]
    fn tighten(
        &self,
        project: &ProjectState,
        to: &mut Edited,
        on: &On,
        sets: &[Together],
        against: &Against,
        method: Method,
        settings: &tightening::Settings,
        (sensitivity, leave): (f64, &[f64]),
    ) -> Result<(), ArrangeError> {
        let (from, until) = on.span();
        let mut all = Vec::new();
        for set in sets {
            let item = &set.heard;
            let span = (item.position.max(from), item.end().min(until));
            if span.1 - span.0 < 0.1 {
                continue;
            }
            if set.items.iter().any(|item| !item.stretch_markers.is_empty()) && method == Method::Stretch {
                to.leave(item.id, "it's stretched already");
                continue;
            }
            // Heard whole, with the tail of what's before the stretch.
            let part = listen(&self.media, &[as_recorded(item)], span)?;
            let notes = notes_of(&part, sensitivity);
            if notes.is_empty() {
                continue;
            }
            let moves = self.moves(project, against, &part, &notes, span, settings, sensitivity)?;
            let moves: Vec<tightening::Move> = moves
                .into_iter()
                .map(|m| {
                    if leave.iter().any(|at| (at - m.from).abs() < 0.005) {
                        tightening::Move { to: m.from, ..m }
                    } else {
                        m
                    }
                })
                .collect();
            for m in moves.iter().filter(|m| (m.to - m.from).abs() > 1e-6) {
                to.report.spots.push(Spot {
                    to: Some(m.to),
                    ..spot(item.track, "note", (m.from, m.from), m.sure)
                });
            }
            let mut groups = BTreeMap::new();
            for item in &set.items {
                match method {
                    Method::Slice => sliced(
                        to,
                        item,
                        &tightening::pieces(&moves, span, &|a, b| quietest(&part, a, b), settings),
                        span,
                        &mut groups,
                    )?,
                    Method::Stretch => stretched(to, item, &tightening::markers(&moves, span, settings), span)?,
                }
            }
            all.extend(moves);
        }
        if all.is_empty() {
            return Err(nothing("no note was heard in them"));
        }
        let tight = tightening::tightness(&all);
        to.report.tightness = Some(Tight {
            notes: tight.notes as u32,
            moved: tight.moved as u32,
            before_ms: tight.before_ms,
            after_ms: tight.after_ms,
            worst_ms: tight.worst_ms,
            unsure: tight.unsure.len() as u32,
        });
        Ok(())
    }

    /// Where each note goes, in song time.
    #[expect(clippy::too_many_arguments, reason = "what's heard and how, handed on")]
    fn moves(
        &self,
        project: &ProjectState,
        against: &Against,
        part: &Heard,
        notes: &[tightening::Note],
        span: (f64, f64),
        settings: &tightening::Settings,
        sensitivity: f64,
    ) -> Result<Vec<tightening::Move>, ArrangeError> {
        // A little either side: what a note at the edge follows may be past it.
        let around = ((span.0 - settings.window).max(0.0), span.1 + settings.window);
        Ok(match against {
            Against::Hits(tracks) => {
                let mut hits = Vec::new();
                for track in tracks {
                    hits.extend(notes_of(&self.track_heard(project, *track, around)?, sensitivity));
                }
                hits.sort_by(|a, b| a.at.total_cmp(&b.at));
                if hits.is_empty() {
                    return Err(nothing("nothing is struck on the tracks to follow there"));
                }
                tightening::against_hits(notes, &hits, None, settings)
            }
            Against::Lead(track) => {
                let lead = self.track_heard(project, *track, span)?;
                let lead = if lead.rate == part.rate {
                    lead.samples
                } else {
                    resampled(&lead, part.rate, part.samples.len())
                };
                let shift = |by: f64| move |note: &tightening::Note| tightening::Note { at: note.at + by, ..*note };
                let here: Vec<tightening::Note> = notes.iter().map(shift(-span.0)).collect();
                tightening::against_lead(&part.samples, &lead, part.rate, &here, settings)
                    .into_iter()
                    .map(|m| tightening::Move {
                        from: m.from + span.0,
                        to: m.to + span.0,
                        against: m.against.map(|at| at + span.0),
                        ..m
                    })
                    .collect()
            }
            Against::Grid(steps) => {
                let steps = f64::from((*steps).clamp(1, 32));
                let tempo = &project.tempo;
                let (first, last) = (tempo.beats_at(Seconds(around.0)).0, tempo.beats_at(Seconds(around.1)).0);
                let lines: Vec<f64> = ((first * steps).floor() as i64..=(last * steps).ceil() as i64)
                    .map(|n| tempo.seconds_at(Beats(n as f64 / steps)).0)
                    .collect();
                tightening::against_hits(notes, &[], Some(&lines), settings)
            }
        })
    }

    /// What plays on a track over a stretch, as recorded.
    fn track_heard(&self, project: &ProjectState, track: TrackId, span: (f64, f64)) -> Result<Heard, ArrangeError> {
        if project.tracks.get(track).is_none() {
            return Err(ArrangeError::NoSuchTrack { id: track });
        }
        let items: Vec<Item> = project
            .items
            .on(track)
            .filter(|item| is_audio(item) && item.position < span.1 && item.end() > span.0 && plays(project, item))
            .cloned()
            .collect();
        listen(&self.media, &items, span)
    }

    /// The nearest note, word or item edge after `at` (or before it).
    fn next_attack(&self, project: &ProjectState, tracks: &[TrackId], at: f64, back: bool) -> Result<Option<f64>, ArrangeError> {
        const PAST: f64 = 0.004;
        let nearest = |found: &mut Option<f64>, place: f64| {
            let ahead = if back { place < at - PAST } else { place > at + PAST };
            if ahead && found.is_none_or(|best| if back { place > best } else { place < best }) {
                *found = Some(place);
            }
        };
        let mut found = None;
        for track in tracks {
            let items: Vec<Item> = project
                .items
                .on(*track)
                .filter(|item| is_audio(item) && plays(project, item))
                .cloned()
                .collect();
            for item in &items {
                nearest(&mut found, item.position);
                nearest(&mut found, item.end());
            }
            // Heard a stretch at a time, up to the nearest edge or attack so far.
            let mut look = if back { (at - LOOK, at) } else { (at, at + LOOK) };
            while let Some(edge) = found {
                if if back { edge >= look.1 } else { edge <= look.0 } {
                    break;
                }
                let inside: Vec<Item> = items
                    .iter()
                    .filter(|item| item.position < look.1 && item.end() > look.0)
                    .cloned()
                    .collect();
                if !inside.is_empty() {
                    // Some before it, so an attack at its start is heard as one.
                    let heard = listen(&self.media, &inside, ((look.0 - 0.25).max(0.0), look.1 + 0.05))?;
                    let before = found;
                    for attack in cleanup::attacks(&heard.samples, heard.rate, 0.5) {
                        nearest(&mut found, heard.from + attack);
                    }
                    if found != before {
                        break;
                    }
                }
                look = if back { (look.0 - LOOK, look.0) } else { (look.1, look.1 + LOOK) };
            }
        }
        Ok(found)
    }
}

/// The average level of what sounds: of the 50 ms stretches within 30 dB of the loudest.
fn average(heard: &Heard) -> f64 {
    let frame = ((heard.rate * 0.05) as usize).max(1);
    let powers: Vec<f64> = heard
        .samples
        .chunks(frame)
        .map(|chunk| chunk.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / chunk.len() as f64)
        .collect();
    let loudest = powers.iter().copied().fold(0.0, f64::max);
    let sounding: Vec<f64> = powers.into_iter().filter(|power| *power > loudest * 0.001).collect();
    (sounding.iter().sum::<f64>() / sounding.len().max(1) as f64).sqrt()
}

/// The notes heard, in song time, each as strong as its first 30 ms.
fn notes_of(heard: &Heard, sensitivity: f64) -> Vec<tightening::Note> {
    let window = (heard.rate * 0.03) as usize;
    let peak = |at: f64| {
        let start = (at * heard.rate) as usize;
        heard.samples[start.min(heard.samples.len())..(start + window).min(heard.samples.len())]
            .iter()
            .fold(0.0_f64, |peak, s| peak.max(f64::from(s.abs())))
    };
    let attacks: Vec<(f64, f64)> = cleanup::attacks(&heard.samples, heard.rate, sensitivity)
        .into_iter()
        .map(|at| (at, peak(at)))
        .collect();
    let loudest = attacks.iter().map(|(_, peak)| *peak).fold(f64::MIN_POSITIVE, f64::max);
    attacks
        .into_iter()
        .map(|(at, peak)| tightening::Note {
            at: heard.from + at,
            strength: (peak / loudest).clamp(0.0, 1.0),
        })
        .collect()
}

/// The quietest moment from `a` to `b` in song time: a zero crossing there.
fn quietest(heard: &Heard, a: f64, b: f64) -> f64 {
    let frame = ((heard.rate * 0.002) as usize).max(1);
    let (first, last) = (heard.index(a).unwrap_or(0), heard.index(b).unwrap_or(heard.samples.len()));
    let power = |start: usize| {
        heard.samples[start..(start + frame).min(last)]
            .iter()
            .map(|s| f64::from(*s).powi(2))
            .sum::<f64>()
    };
    let Some(start) = (first..last.saturating_sub(frame))
        .step_by(frame)
        .min_by(|a, b| power(*a).total_cmp(&power(*b)))
    else {
        return a;
    };
    let at = cleanup::zero_near(&heard.samples, heard.rate, (start + frame / 2) as f64 / heard.rate, 0.001);
    (heard.from + at).clamp(a, b)
}

/// `heard` at another rate, `length` samples of it, in straight lines.
fn resampled(heard: &Heard, rate: f64, length: usize) -> Vec<f32> {
    let sample = |k: usize| heard.samples.get(k).copied().unwrap_or(0.0);
    (0..length)
        .map(|i| {
            let at = i as f64 / rate * heard.rate;
            let (k, frac) = (at as usize, at.fract() as f32);
            sample(k) + (sample(k + 1) - sample(k)) * frac
        })
        .collect()
}

/// The pieces `items` are in by now: themselves and what was cut from them.
fn pieces_of(to: &Edited, items: &[Item]) -> Vec<Item> {
    let within = |piece: &Item| {
        items.iter().any(|item| {
            item.track == piece.track
                && item.lane == piece.lane
                && piece.position >= item.position - TURNED
                && piece.end() <= item.end() + TURNED
        })
    };
    let mine = |piece: &&Item| items.iter().any(|item| item.id == piece.id) || to.report.made.contains(&piece.id);
    to.items.all().iter().filter(mine).filter(|piece| within(piece)).cloned().collect()
}

/// Each of `spans` (in order) taken out of `items`, the ends it leaves faded.
fn take_out(to: &mut Edited, items: &[Item], spans: &[(f64, f64)], fade: f64) -> Result<(), ArrangeError> {
    if spans.is_empty() {
        return Ok(());
    }
    let at: Vec<f64> = spans.iter().flat_map(|(a, b)| [*a, *b]).collect();
    item_editing::cut(to, items, &at)?;
    let inside = |time: f64| spans.iter().any(|(a, b)| (*a..*b).contains(&time));
    let edge = |time: f64| at.iter().any(|at| (at - time).abs() < 1e-6);
    for piece in pieces_of(to, items) {
        if inside(piece.position + piece.length / 2.0) {
            to.make(ItemAction::RemoveItem { id: piece.id })?;
            to.report.made.retain(|made| *made != piece.id);
            continue;
        }
        let short = Fade {
            seconds: fade.min(piece.length / 2.0),
            ..Fade::NONE
        };
        if edge(piece.position) {
            to.fade(piece.id, FadeEnd::In, short)?;
        }
        if edge(piece.end()) {
            to.fade(piece.id, FadeEnd::Out, short)?;
        }
    }
    Ok(())
}

/// Each of `found` (in order) in `item` turned down, crossfaded into what's
/// around it. The two sides are one recording, so a straight crossfade
/// keeps the level between them.
fn turn_down(to: &mut Edited, item: &Item, found: &[(&str, (f64, f64), f64, f64)]) -> Result<(), ArrangeError> {
    let mut rest = item.id;
    for (what, (a, b), db, join) in found {
        let before = to.item(rest);
        let sound = match to.split(rest, *a)? {
            Some(later) => later,
            None => rest,
        };
        let after = to.split(sound, *b)?;
        let gain = to.item(sound).map_or(1.0, |item| gain_of(&item));
        to.gain(sound, gain * from_db(-db), Some(what))?;
        let join = join.min((b - a) / 3.0);
        if sound != rest && before.is_some() {
            to.crossfade(rest, sound, *a, join, FadeShape::Linear)?;
        }
        let Some(after) = after else { break };
        to.crossfade(sound, after, *b, join, FadeShape::Linear)?;
        rest = after;
    }
    Ok(())
}

/// `item` made of `pieces`, each playing where it goes; what's outside `span` stays.
fn sliced(
    to: &mut Edited,
    item: &Item,
    pieces: &[tightening::Piece],
    span: (f64, f64),
    groups: &mut BTreeMap<usize, u32>,
) -> Result<(), ArrangeError> {
    let still = |piece: &tightening::Piece| (piece.from.0 - piece.to.0).abs() < 1e-6;
    if pieces.iter().all(still) {
        return Ok(());
    }
    // What's before and after the stretch stays an item of its own.
    let mut middle = item.id;
    if span.0 > item.position
        && let Some(later) = to.split(middle, span.0)?
    {
        middle = later;
    }
    to.split(middle, span.1)?;
    let Some(whole) = to.item(middle) else { return Ok(()) };
    to.make(ItemAction::RemoveItem { id: middle })?;
    to.report.made.retain(|made| *made != middle);
    let last = pieces.len() - 1;
    for (n, piece) in pieces.iter().enumerate() {
        // The first keeps the item's id, so it stays the one selected.
        let id = if n == 0 { middle } else { to.fresh() };
        let group = whole.group.map(|group| {
            if n == 0 {
                group
            } else {
                *groups.entry(n).or_insert_with(|| to.fresh_group())
            }
        });
        // No further than its recording goes.
        let (before, after) = whole.room();
        let (from, till) = (piece.from.0.max(whole.position - before), piece.from.1.min(whole.end() + after));
        let length = till - from;
        if length < 0.001 {
            continue;
        }
        let fade = |seconds: f64| Fade {
            seconds: seconds.clamp(0.0, length / 2.0),
            shape: FadeShape::EqualPower,
            curve: 0.0,
        };
        let mut cut = whole.clone();
        cut.cut_to(from, till);
        let made = Item {
            id,
            group,
            position: piece.to.0 + (from - piece.from.0),
            offset: cut.offset.max(0.0),
            fade_in: if n == 0 { whole.fade_in } else { fade(piece.fade_in) },
            fade_out: if n == last { whole.fade_out } else { fade(piece.fade_out) },
            snap_offset: 0.0,
            beats: None,
            ..cut
        };
        to.make(ItemAction::AddItem { item: made })?;
        if n > 0 {
            to.report.made.push(id);
        }
    }
    Ok(())
}

/// `item` stretched by `markers`, given in song time.
fn stretched(to: &mut Edited, item: &Item, markers: &[tightening::Marker], span: (f64, f64)) -> Result<(), ArrangeError> {
    if markers.iter().all(|marker| (marker.position - marker.source).abs() < 1e-6) {
        return Ok(());
    }
    let mut middle: ItemId = item.id;
    if span.0 > item.position
        && let Some(later) = to.split(middle, span.0)?
    {
        middle = later;
    }
    to.split(middle, span.1)?;
    let Some(whole) = to.item(middle) else { return Ok(()) };
    for marker in markers {
        let into = if whole.backwards() {
            whole.end() - marker.position
        } else {
            marker.position - whole.position
        };
        let position = into * whole.rate;
        to.make(ItemAction::AddStretchMarker {
            id: middle,
            marker: StretchMarker::new(position, whole.content_time(marker.source)),
        })?;
    }
    Ok(())
}
