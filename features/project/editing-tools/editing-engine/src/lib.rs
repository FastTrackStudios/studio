//! The editing engine: the `editing` contract's [`Editor`], run off the
//! audio thread over the editing libraries and the `media` contract. Only
//! an assembly depends on it.
//!
//! A computed edit is worked out from the [`Song`] and its audio, never
//! applied here: the answer is an [`EditOutcome`], ordinary comping, item
//! and editing actions the caller applies as one undo step.
//!
//! - **Hearing** ([`audio`]): a lane's items over a stretch, through the
//!   `media` contract (the engine's store; no file path of its own).
//! - **Detecting** ([`detect`]): every class of the group at once
//!   (`hits-dsp`), each class's signal track with its key track, the
//!   group's other tracks as bleed refused; one event id across the group.
//! - **Cutting** ([`cut`]): solved as one set (`slip-dsp`), laid out
//!   (`placement-dsp`), the same pieces rendered on every track's edit
//!   lane (`slicing-dsp`), so the group stays phase-locked.
//! - **Quantizing** ([`quantize`]): each moment's target from the settings,
//!   zones, plan and the tempo map's grid (`quantize-dsp` for locked runs),
//!   or the section's own groove ([`pattern`]).
//! - **The written part** ([`written`]): the song's MIDI of what the
//!   player meant, found by name, read through the learned and hand note
//!   map; the reads against it, the groove, the planner (`edit-plan-dsp`),
//!   fills found and grid zones from it.
//! - Leveling (`event-dsp`), notes from events, key notes where a key
//!   track heard nothing, ids renewed from takes.
//!
//! Long work reports progress and can be cancelled through the `jobs`
//! contract when the engine is given one ([`EditingEngine::with_jobs`]):
//! one job per request, a step per stage, cancelled between stages.
//!
//! What it can't work out yet is [`WAITING`], each with what it waits on,
//! and answers [`RequestError::NotYet`].

mod arrange;
mod cache;
pub use arrange::prepare::{Preparation, Worker as AnalysisWorker};
pub mod audio;
pub mod comps;
pub mod cut;
pub mod detect;
mod direct;
pub mod follow;
mod glue;
pub use direct::Direct;
pub use glue::{GlueFiles, with_glue_files};
pub mod judge;
pub mod levels;
pub mod lines;
mod no_hit;
mod passes;
pub mod pattern;
mod printed_notes;
pub mod quantize;
pub mod reinforcement;
mod taken_in;
pub mod written;

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

use editing::{
    ClassLabel, EditAnswer, EditGroup, EditOutcome, EditQuery, EditRequest, EditingAction, Editor, EventId, Method, RequestError, Shift,
    Song, Span, Target,
    request::{BenchFrom, Fix, FixTo},
    service::read_document,
};
use item::KindValue;
use jobs::{JobId, Jobs as _, JobsRef};
use media::MediaStoreRef;
use slip_dsp::{
    fixes::{FixKind, To},
    solve::Edit,
};

use crate::{
    cut::{Base, Ids},
    lines::Lines,
};

/// The action names this engine doesn't work out yet, each with what it
/// waits on. Every other `edit.*` and `edit_read.*` name is served.
pub const WAITING: &[(&str, &str)] = &[];

/// Why a name in [`WAITING`] waits.
#[must_use]
pub fn waiting(name: &str) -> Option<&'static str> {
    WAITING.iter().find(|(n, _)| *n == name).map(|(_, why)| *why)
}

/// The editing engine.
#[derive(Clone)]
pub struct EditingEngine {
    prepared: Option<Preparation>,
    glue: Option<glue::Glue>,
    media: MediaStoreRef,
    jobs: Option<JobsRef>,
}

impl EditingEngine {
    /// An engine hearing audio through `media`.
    #[must_use]
    pub fn new(media: MediaStoreRef) -> EditingEngine {
        EditingEngine {
            media,
            jobs: None,
            glue: None,
            prepared: None,
        }
    }

    /// And reporting each request as a job, which can be cancelled.
    #[must_use]
    pub fn with_jobs(self, jobs: JobsRef) -> EditingEngine {
        EditingEngine { jobs: Some(jobs), ..self }
    }
}

/// One request's job: a step per stage, cancelled between stages.
struct Work<'a> {
    jobs: Option<&'a JobsRef>,
    id: Option<JobId>,
    total: u64,
    done: u64,
}

impl<'a> Work<'a> {
    fn start(jobs: Option<&'a JobsRef>, label: String, total: u64) -> Work<'a> {
        let id = jobs.map(|jobs| jobs.start(label, total, true));
        Work { jobs, id, total, done: 0 }
    }

    /// One stage done; refused when the job was asked to stop.
    fn step(&mut self) -> Result<(), RequestError> {
        self.goes_on()?;
        if let (Some(jobs), Some(id)) = (self.jobs, self.id) {
            self.done += 1;
            let _ = jobs.progress(id, self.done, self.total);
        }
        Ok(())
    }

    /// Refused when the job was asked to stop.
    fn goes_on(&self) -> Result<(), RequestError> {
        match (self.jobs, self.id) {
            (Some(jobs), Some(id)) if jobs.is_cancelled(id) => Err(RequestError::Cancelled),
            _ => Ok(()),
        }
    }
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        if let (Some(jobs), Some(id)) = (self.jobs, self.id) {
            jobs.finish(id);
        }
    }
}

fn group(song: &Song, request: &EditRequest) -> Result<EditGroup, RequestError> {
    song.group(request.group()).cloned()
}

/// A folder's tracks as an edit group with its lanes set up.
fn set_up_kit(song: &Song, id: editing::EditGroupId, folder: Option<track::TrackId>) -> Result<EditOutcome, RequestError> {
    let folder = folder
        .or_else(|| edit_classes_dsp::kit::kit_folder(&edit_classes_dsp::presets::drums(), &song.tracks))
        .ok_or(RequestError::NoKit)?;
    let preset = edit_classes_dsp::kit::preset_of(&song.tracks, folder);
    let holds = |track| song.items.on(track).any(|item| editing::service::source_of(item).is_some());
    let made = edit_classes_dsp::kit::group_of_folder(id, preset, &song.tracks, folder, &holds);
    if made.tracks.is_empty() {
        return Err(RequestError::EmptyFolder { folder });
    }
    let mut outcome = comps::set_up_lanes(song, &song.takes, &made, false, &mut Ids::of(song))?;
    outcome.report.notes.extend(who_is_in(song, &made, folder, &holds));
    outcome.report.notes.extend(recorded_apart(song, &made));
    outcome.editing.insert(0, EditingAction::AddEditGroup { group: made });
    Ok(outcome)
}

/// The mics of `group` that play another lane than the one its edits are
/// made on: what is cut there isn't heard.
fn unheard_edits(song: &Song, group: &EditGroup) -> Vec<String> {
    let other = |t: &editing::GroupTrack| {
        let lanes = t.lanes?;
        let comping = song.lanes.get(&t.track)?;
        let name = song.tracks.get(t.track).map_or("a mic", |t| t.name.as_str());
        let playing = match comping.active()? {
            comping::Choice::Lane(playing) if playing == lanes.edit || playing == lanes.source => return None,
            comping::Choice::Lane(playing) => format!("lane {}", comping.lane(playing)?.name),
            comping::Choice::Comp(id) => {
                let comp = comping.comp(id)?;
                if comp.areas.iter().all(|area| area.lane == lanes.edit) {
                    return None;
                }
                if comp.areas.iter().any(|area| area.lane == lanes.edit) {
                    return Some(format!(
                        "{name} plays comp {}: what that takes from other lanes isn't moved",
                        comp.name
                    ));
                }
                format!("comp {}", comp.name)
            }
        };
        Some(format!("{name} plays {playing}, not its edit: this isn't heard there"))
    };
    group.tracks.iter().filter_map(other).collect()
}

/// Percussion overdubbed a part at a time, made one group: said, as one that
/// is late against another stays so when they're moved as one.
fn recorded_apart(song: &Song, made: &EditGroup) -> Option<String> {
    let spans = |track| song.items.on(track).map(|item| (item.position, item.end())).collect();
    let parts = edit_classes_dsp::kit::performances(&made.tracks, &spans);
    if made.preset.name != "percussion" || parts.len() < 2 {
        return None;
    }
    let name = |t: &editing::GroupTrack| {
        song.tracks
            .get(t.track)
            .map_or_else(String::new, |track| format!("{} (track {})", track.name, t.track.0))
    };
    let parts: Vec<String> = parts
        .iter()
        .map(|part| part.iter().map(name).collect::<Vec<_>>().join(" with "))
        .collect();
    Some(format!(
        "recorded apart, and moved as one while they're one group: {} (set each up as a group of its own instead, folder: its track)",
        parts.join(", ")
    ))
}

/// Which tracks `made` has, each with its drum, and which of `folder` it
/// left out.
fn who_is_in(song: &Song, made: &EditGroup, folder: track::TrackId, holds: &dyn Fn(track::TrackId) -> bool) -> Vec<String> {
    let name = |id: track::TrackId| song.tracks.get(id).map_or_else(|| format!("track {}", id.0), |t| t.name.clone());
    let member = |t: &editing::GroupTrack| match t.classes.iter().next() {
        Some(class) => format!("{} ({})", name(t.track), class.0),
        None => format!("{} (no drum of its own)", name(t.track)),
    };
    let inside = |id: track::TrackId| {
        std::iter::successors(song.tracks.get(id), |t| song.tracks.get(t.parent?))
            .skip(1)
            .take(song.tracks.all().len())
            .any(|t| t.id == folder)
    };
    let left: Vec<String> = song
        .tracks
        .all()
        .iter()
        .filter(|t| inside(t.id) && holds(t.id) && !made.has(t.id))
        .map(|t| t.name.clone())
        .collect();
    let members: Vec<String> = made.tracks.iter().map(member).collect();
    let mut notes = vec![format!("cut together: {}", members.join(", "))];
    if !left.is_empty() {
        notes.push(format!(
            "left out, not this kit's: {} (set each part up as a group of its own)",
            left.join(", ")
        ));
    }
    notes
}

fn editing_only(actions: Vec<EditingAction>) -> EditOutcome {
    EditOutcome {
        editing: actions,
        ..EditOutcome::default()
    }
}

fn timed(report: &mut editing::Report, stage: &str, since: Instant) {
    report.took_ms.push((stage.to_string(), since.elapsed().as_secs_f64() * 1000.0));
}

impl EditingEngine {
    /// The takes comped into the edit since it was cut made part of it, and
    /// their hits found, for `request` to hear and move with the rest: what
    /// that takes, and the song after. None when there are none, or
    /// `request` is of hits it names.
    fn with_takes_in(&self, song: &Song, request: &EditRequest) -> Result<Option<(EditOutcome, Song)>, RequestError> {
        let hears = matches!(
            request,
            EditRequest::Detect { .. } | EditRequest::QuantizeEvents { .. } | EditRequest::Requantize { .. }
        );
        // The request says so itself when its group isn't there.
        let Some(group) = song.group(request.group()).ok().filter(|_| hears) else {
            return Ok(None);
        };
        let Some(taken_in::TakenIn {
            mut outcome,
            heard,
            replaced,
        }) = taken_in::taken_in(song, group)?
        else {
            return Ok(None);
        };
        if !group.passes.is_empty() && group.passes.iter().all(|p| p.complete) {
            outcome.editing.retain(|a| !matches!(a, EditingAction::ForgetEvents { .. }));
            let song = song.after(&outcome)?;
            return Ok(Some((outcome, song)));
        }
        let mut song = song.after(&outcome)?;
        for (span, classes) in heard {
            // A trigger with no matching take still holds the old performance.
            // In a quiet swipe even its noise can become the loudest spike.
            let mut group = song.group(request.group())?.clone();
            group.tracks.retain(|mic| {
                replaced
                    .iter()
                    .any(|(part, track)| mic.track == *track && part.from < span.to && span.from < part.to)
            });
            let patch = editing::DetectPatch::default();
            match detect::detect(&self.media, &song, &group, Some(span), &classes, &patch, || Ok(())) {
                Ok((found, notes)) => {
                    let found = editing_only(vec![found]);
                    song = song.after(&found)?;
                    outcome.editing.extend(found.editing);
                    outcome.report.notes.extend(notes);
                }
                Err(why) => outcome.report.notes.push(format!("no hits found in it: {why}")),
            }
        }
        Ok(Some((outcome, song)))
    }

    /// Detect, as [`EditRequest::Detect`] asks.
    fn detect(
        &self,
        song: &Song,
        group: &EditGroup,
        span: Option<Span>,
        classes: &[ClassLabel],
        patch: &editing::DetectPatch,
        work: &mut Work<'_>,
    ) -> Result<EditOutcome, RequestError> {
        let song = comps::as_cut(song, group);
        work.total += group.tracks.len() as u64;
        // A mic shared by two drums can be heard twice. Count this read,
        // the end of detection and the final edit step.
        let next = || {
            work.total = work.total.max(work.done + 3);
            work.step()
        };
        let (found, unheard) = detect::detect(&self.media, &song, song.group(group.id)?, span, classes, patch, next)?;
        let count = if let EditingAction::ReplaceFound { events, .. } = &found {
            events.len()
        } else {
            0
        };
        let others = detect::of_other_takes(&song, song.group(group.id)?, span);
        let forgotten = (!others.is_empty()).then(|| EditingAction::ForgetEvents {
            id: group.id,
            spans: others,
            classes: Vec::new(),
        });
        let mut outcome = editing_only(forgotten.into_iter().chain([found]).collect());
        outcome.report.notes = unheard;
        outcome.report.events = count as u32;
        Ok(outcome)
    }

    /// Quantize: targets, then the cut.
    fn quantize(&self, song: &Song, group: &EditGroup, asked: &quantize::Asked<'_>, ids: &mut Ids) -> Result<EditOutcome, RequestError> {
        let base = asked.base;
        let performance = cut::performance(song, group, base);
        let targets = quantize::targets(song, group, &performance.strokes, asked)?;
        let settings = group.settings.with(asked.patch);
        let stretching = settings.method == Method::Stretch;
        let mut edit = Edit {
            targets: targets.targets,
            ..Edit::default()
        };
        if let Some(plan) = asked
            .lines
            .planned
            .as_ref()
            .filter(|_| matches!(settings.target, Target::Planned | Target::Follow(_)))
        {
            let planned = written::decisions(plan);
            // The plan is the whole song's: only what was asked for, and
            // nothing a hand has placed (unless it starts again without).
            let reach = quantize::reach(song, asked)?;
            let hand_kept = base == Base::Now || asked.keep_manual;
            let asked_for: BTreeSet<&str> = group
                .events
                .iter()
                .filter(|e| reach.as_ref().is_none_or(|spans| spans.iter().any(|s| s.contains(e.at))))
                .filter(|e| !(asked.leaves(song, e) || (hand_kept && e.placed.is_some())))
                .map(|e| e.id.0.as_str())
                .collect();
            let ours = |id: &String| asked_for.contains(id.as_str());
            edit.remove = planned.remove.into_iter().filter(ours).collect();
            edit.delete = planned.delete.into_iter().filter(ours).collect();
            // Only what rides an event this moves.
            edit.rides = planned
                .rides
                .into_iter()
                .filter(|(rider, lead)| ours(rider) && edit.targets.contains_key(lead))
                .collect();
        }
        let mut said = unheard_edits(song, group);
        said.extend(left_beside(song, group));
        if matches!(settings.target, Target::Planned | Target::Follow(_))
            && asked.patch.swing.is_some_and(|swing| swing != editing::STRAIGHT)
        {
            said.push("swing isn't used: the lines are the planner's (target Grid with a grid takes it)".into());
        }
        let (edit, kept) = cut::settle_strokes(&performance.strokes, &settings, edit, &targets.staying, &targets.fallback);
        let mut outcome = cut::cut_performance(song, group, &settings, &edit, performance, stretching, ids)?;
        // On its line now (or, started again without them, where the
        // recording has it), it is no longer where a hand put it.
        let let_go = |e: &&editing::Event| base == Base::Recorded || edit.targets.contains_key(&e.id.0);
        let placed: BTreeMap<EventId, Option<f64>> = group
            .events
            .iter()
            .filter(|e| e.placed.is_some() && !asked.keep_manual)
            .filter(let_go)
            .map(|e| (e.id.clone(), None))
            .collect();
        if !placed.is_empty() {
            outcome.editing.push(EditingAction::SetPlaced { id: group.id, placed });
        }
        outcome.report.notes.extend(said);
        outcome.report.notes.extend(targets.notes);
        outcome.report.notes.extend(kept);
        Ok(outcome)
    }

    fn fix(song: &Song, group: &EditGroup, fixes: &[Fix]) -> Result<Edit, RequestError> {
        let strokes = cut::strokes(song, group, Base::Now);
        let at = |address: &str| -> Result<f64, RequestError> {
            let bar = slip_dsp::list::parse_at(address).map_err(|_| RequestError::BadAddress {
                address: address.to_string(),
            })?;
            Ok(song
                .tempo
                .seconds_at_bar(tempo_map::BarPosition {
                    bar: bar.bar,
                    beat: bar.beat,
                    fraction: bar.fraction,
                })
                .0)
        };
        let mut asked = Vec::new();
        for fix in fixes {
            let (address, class, kind) = match fix {
                Fix::Move { at: address, to, class } => {
                    let to = match to {
                        FixTo::Address(to) => To::At(at(to)?),
                        FixTo::Seconds(s) => To::At(*s),
                        FixTo::Ms(ms) => To::By(*ms),
                    };
                    (address, class, FixKind::Move { at: at(address)?, to })
                }
                Fix::Remove { at: address, class } => (address, class, FixKind::Remove(at(address)?)),
                Fix::Delete { at: address, class } => (address, class, FixKind::Delete(at(address)?)),
            };
            asked.push((address.clone(), class.as_ref().map(|c| c.0.as_str()), kind));
        }
        let (fixed, _) = slip_dsp::fixes::resolve(&strokes, &asked).map_err(|why| RequestError::NothingThere { address: why })?;
        Ok(slip_dsp::solve::Edit::from_decisions(&fixed.to_decisions()))
    }

    /// The marker of `id` put at `to`, or on the attack there, and what rides
    /// it with it. Each is as loud as what is under it then.
    fn move_marker(&self, song: &Song, group: &EditGroup, id: &EventId, to: Shift, snap: bool) -> Result<EditOutcome, RequestError> {
        let was = group
            .event(id)
            .ok_or_else(|| editing::EditingError::NoSuchEvent { id: id.clone() })?;
        let ids: Vec<EventId> = group.with_riders(id).into_iter().map(|event| event.id.clone()).collect();
        let heard = comps::as_cut(song, group);
        // The marks that go along aren't ones to stay clear of.
        let mut others = heard.group(group.id)?.clone();
        others.events.retain(|event| !ids.contains(&event.id));
        let to = detect::snapped(&self.media, &heard, &others, &was.class, to.from(was.at), snap)?;
        let mut moved = group.marker_moved(id, to)?;
        // Measure against the new positions of the whole flam.
        others.events.extend(moved.iter().cloned());
        for event in &mut moved {
            event.peak_db = detect::peak_at(&self.media, &heard, &others, &event.class, event.at);
        }
        let mut actions = vec![EditingAction::RemoveEditEvents { id: group.id, ids }];
        actions.extend(moved.into_iter().map(|event| EditingAction::AddEvent { id: group.id, event }));
        Ok(editing_only(actions))
    }

    fn work(&self, song: &Song, request: &EditRequest, work: &mut Work<'_>) -> Result<EditOutcome, RequestError> {
        if let EditRequest::SetUpKit { group, folder } = request {
            return set_up_kit(song, *group, *folder);
        }
        let group = group(song, request)?;
        let mut ids = Ids::of(song);
        let started = Instant::now();
        // The track hits are written on again, and the pitches that are theirs.
        let mut rewritten = None;
        let mut outcome = match request {
            EditRequest::SetUpKit { .. } => unreachable!("answered above: its group isn't there yet"),
            EditRequest::SetUpLanes { reset, .. } => comps::set_up_lanes(song, &song.takes, &group, *reset, &mut ids)?,
            EditRequest::MarkKinds { .. } => editing_only(editing::service::kinds_marked(song, &group)),
            EditRequest::Detect {
                all_takes: true,
                span,
                classes,
                settings,
                ..
            } => self.every_take(song, &group, *span, classes, settings, work)?,
            EditRequest::Detect {
                span, classes, settings, ..
            } => {
                let found = self.detect(song, &group, *span, classes, settings, work)?;
                work.step()?;
                found
            }
            EditRequest::AddSnappedEvent {
                class,
                at,
                now,
                snap,
                note,
                ..
            } => {
                let recorded = if *now { detect::recorded_at(song, &group, class, *at) } else { *at };
                let heard = comps::as_cut(song, &group);
                let cut = heard.group(group.id)?;
                let at = detect::snapped(&self.media, &heard, cut, class, recorded, *snap)?;
                let there = |event: &&editing::Event| event.class == *class && (event.at - at).abs() < editing::events::SAME_STROKE;
                if let Some(event) = group.events.iter().find(there).filter(|_| *snap) {
                    return Err(editing::EditingError::EventExists { id: event.id.clone() }.into());
                }
                let mut made = detect::by_hand(class, at, note);
                if let Some(mic) = detect::source_at(&heard, cut, class, at)
                    && let Some(item) = heard.source_items(mic).into_iter().find(|i| i.position <= at && at < i.end())
                    && let Some(source) = editing::service::source_of(&item)
                {
                    made.take = editing::TakeKey(source.to_owned());
                    made.id.0.push_str(&format!("~{source}"));
                }
                let event = editing::Event {
                    peak_db: detect::peak_at(&self.media, &heard, cut, class, at),
                    // A stroke that was here may have been moved away.
                    id: made.id.beside(|id| group.event(id).is_some()),
                    ..made
                };
                editing_only(vec![EditingAction::AddEvent { id: group.id, event }])
            }
            EditRequest::MoveMarker { id, to, snap, .. } => self.move_marker(song, &group, id, *to, *snap)?,
            EditRequest::Apply { decisions, list, .. } => {
                let mut edit = Edit::from_decisions(decisions);
                if let Some(list) = list {
                    let strokes = cut::strokes(song, &group, Base::Now);
                    let matched = slip_dsp::list::match_list(&slip_dsp::list::EditList::from_contract(list), &strokes);
                    edit.targets.extend(matched.targets);
                }
                let mut outcome = cut::cut(song, &group, &group.settings, &edit, Base::Now, &mut ids)?;
                outcome.editing.extend(markers_gone(&group, &edit));
                outcome
            }
            EditRequest::Fix { fixes, .. } => {
                let mut edit = Self::fix(song, &group, fixes)?;
                // The quieter stroke of a flam goes where the other goes.
                let playing = song.playing(&group);
                for event in &group.events {
                    let Some(leader) = rides(&group, &playing, event).filter(|_| edit.targets.contains_key(&event.id.0)) else {
                        continue;
                    };
                    if !edit.targets.contains_key(&leader.0) {
                        return Err(RequestError::Refused {
                            why: format!("{} goes where {} goes: move that one", event.id.0, leader.0),
                        });
                    }
                    edit.targets.remove(&event.id.0);
                }
                let mut outcome = cut::cut(song, &group, &group.settings, &edit, Base::Now, &mut ids)?;
                // A hand's word, as a place and a removal are: the next
                // quantize leaves the one and finds no other.
                if !edit.targets.is_empty() {
                    outcome.editing.push(EditingAction::SetPlaced {
                        id: group.id,
                        placed: edit.targets.iter().map(|(id, at)| (EventId(id.clone()), Some(*at))).collect(),
                    });
                }
                outcome.editing.extend(markers_gone(&group, &edit));
                outcome
            }
            EditRequest::QuantizeEvents {
                place,
                settings,
                lock,
                plan,
                ..
            } => {
                let lines = Lines::read(&self.media, song, &group, &group.settings.with(settings), plan)?;
                let asked = quantize::Asked {
                    lines: &lines,
                    place,
                    patch: settings,
                    lock: lock.as_ref(),
                    plan,
                    base: Base::Now,
                    keep_manual: false,
                };
                self.quantize(song, &group, &asked, &mut ids)?
            }
            EditRequest::Requantize { plan, keep_manual, .. } => {
                let steps = plan.clone().unwrap_or_else(|| group.plan.clone());
                let lines = Lines::read(&self.media, song, &group, &group.settings, &steps)?;
                let asked = quantize::Asked {
                    lines: &lines,
                    place: &editing::Where::everywhere(),
                    patch: &editing::Patch::default(),
                    lock: None,
                    plan: &steps,
                    base: Base::Recorded,
                    keep_manual: *keep_manual,
                };
                let mut outcome = self.quantize(song, &group, &asked, &mut ids)?;
                if let Some(steps) = plan {
                    outcome.editing.push(EditingAction::SetPlan {
                        id: group.id,
                        steps: steps.clone(),
                    });
                }
                outcome
            }
            EditRequest::Revert {
                place, hold, keep_manual, ..
            } => {
                cut::forwards(song, &group)?;
                let spans: Vec<Span> = song
                    .spans(place)?
                    .into_iter()
                    .map(|span| cut::between_hits(song, &group, span))
                    .collect();
                let mut outcome = EditOutcome {
                    items: cut::revert(song, &group, &spans, group.settings.xfade_ms / 1000.0, &mut ids),
                    ..EditOutcome::default()
                };
                let by_hand: Vec<(&EventId, f64)> = group
                    .events
                    .iter()
                    .filter(|e| spans.iter().any(|s| s.from <= e.at && e.at < s.to))
                    .filter_map(|e| Some((&e.id, e.placed?)))
                    .collect();
                if *keep_manual && !by_hand.is_empty() {
                    // Cut again where the hand placed them, from the stretch as recorded.
                    let edit = Edit {
                        targets: by_hand.iter().map(|(id, at)| (id.0.clone(), *at)).collect(),
                        ..Edit::default()
                    };
                    let again = cut::cut(&song.after(&outcome)?, &group, &group.settings, &edit, Base::Now, &mut ids)?;
                    outcome.items.extend(again.items);
                    outcome.editing.extend(again.editing);
                    outcome.report = again.report;
                } else if !by_hand.is_empty() {
                    // As recorded: a requantize that keeps hand placements doesn't bring these back.
                    outcome.editing.push(EditingAction::SetPlaced {
                        id: group.id,
                        placed: by_hand.iter().map(|(id, _)| ((*id).clone(), None)).collect(),
                    });
                }
                if *hold {
                    let mut next = group.zones.iter().map(|z| z.id.0).max().unwrap_or(0);
                    for span in spans {
                        next += 1;
                        outcome.editing.push(EditingAction::AddZone {
                            id: group.id,
                            zone: editing::Zone {
                                id: editing::ZoneId(next),
                                start: span.from,
                                end: span.to,
                                kind: editing::ZoneKind::Protect,
                                origin: editing::ZoneOrigin::Manual,
                                note: "reverted".into(),
                                grid: None,
                            },
                        });
                    }
                }
                outcome
            }
            EditRequest::Place { ids: named, to, snap, .. } => {
                let mut edit = Edit::default();
                let playing = song.playing(&group);
                let mut left = Vec::new();
                for id in named {
                    let event = group
                        .event(id)
                        .ok_or_else(|| editing::EditingError::NoSuchEvent { id: id.clone() })?;
                    let Some(now) = playing.plays(event) else {
                        left.push(format!("{} plays nowhere: left", id.0));
                        continue;
                    };
                    if let Some(leader) = rides(&group, &playing, event) {
                        if !named.contains(leader) {
                            left.push(format!("{} goes where {} goes: move that one", id.0, leader.0));
                        }
                        continue;
                    }
                    let goes = to.from(now);
                    edit.targets
                        .insert(id.0.clone(), if *snap { quantize::snap(song, goes) } else { goes });
                }
                if edit.targets.is_empty() && !left.is_empty() {
                    return Err(RequestError::Refused { why: left.join("; ") });
                }
                let mut outcome = cut::cut(song, &group, &group.settings, &edit, Base::Now, &mut ids)?;
                outcome.report.notes.extend(left);
                outcome.editing.push(EditingAction::SetPlaced {
                    id: group.id,
                    placed: edit.targets.iter().map(|(id, at)| (EventId(id.clone()), Some(*at))).collect(),
                });
                outcome
            }
            EditRequest::Delete { ids: named, .. } => {
                let edit = Edit {
                    delete: named.iter().map(|id| id.0.clone()).collect(),
                    ..Edit::default()
                };
                cut::cut(song, &group, &group.settings, &edit, Base::Now, &mut ids)?
            }
            EditRequest::FillGaps { place, .. } => {
                let (items, filled) = judge::fill_gaps(song, &group, &song.spans(place)?, &mut ids)?;
                let mut outcome = EditOutcome {
                    items,
                    ..EditOutcome::default()
                };
                outcome.report.notes.push(format!("{filled} gaps filled"));
                outcome
            }
            EditRequest::PutBack { span, by_ms, .. } => editing::standing::put_back(song, &group, *span, *by_ms),
            EditRequest::LockInPlace { locked, .. } => editing::standing::lock_in_place(song, &group, *locked),
            EditRequest::RemoveSpan { span, tracks, .. } => {
                cut::forwards(song, &group)?;
                EditOutcome {
                    items: cut::remove_span(song, &group, *span, tracks, &mut ids),
                    ..EditOutcome::default()
                }
            }
            EditRequest::Level {
                place,
                classes,
                consistency,
                range_db,
                whole_song,
                ..
            } => level(song, &group, place, classes, *consistency, *range_db, *whole_song)?,
            EditRequest::SetStrength {
                ids,
                place,
                classes,
                change,
                ..
            } => editing::strength::set(song, &group, ids, place, classes, *change)?,
            EditRequest::EventsToNotes { track, classes, .. } => {
                let events: Vec<editing::Event> = group
                    .events
                    .iter()
                    .filter(|e| classes.is_empty() || classes.contains(&e.class))
                    .cloned()
                    .collect();
                let playing = song.playing(&group);
                rewritten = Some((*track, pitches_of(&group, classes)));
                EditOutcome {
                    notes: event_dsp::notes::events_to_notes(&events, *track, |c| group.note_of(c), |e| playing.heard(e)),
                    ..EditOutcome::default()
                }
            }
            EditRequest::KeyFromEvents { classes, .. } => {
                let mut notes = Vec::new();
                let events = as_heard(song, &group);
                let asked: Vec<ClassLabel> = if classes.is_empty() {
                    group.tracks.iter().filter(|t| t.key).flat_map(|t| t.classes.clone()).collect()
                } else {
                    classes.clone()
                };
                for class in asked {
                    let Some(key) = group.sources(&class).find(|t| t.key) else {
                        continue;
                    };
                    let Some(at) = event_dsp::key_from_events::dead_key_events(&events, &class.0) else {
                        continue;
                    };
                    let pitch = group.note_of(&class).ok_or_else(|| RequestError::NoNote { class: class.clone() })?;
                    notes.extend(event_dsp::key_from_events::clicks(&at, key.track, pitch));
                }
                EditOutcome {
                    notes,
                    ..EditOutcome::default()
                }
            }
            EditRequest::RenewIds { .. } => {
                let mut renames = BTreeMap::new();
                let mut takes: BTreeMap<&str, Vec<editing::Event>> = BTreeMap::new();
                for e in &group.events {
                    takes.entry(e.take.0.as_str()).or_default().push(e.clone());
                }
                for (take, events) in takes.into_iter().filter(|(take, _)| !take.is_empty()) {
                    let tag = event_dsp::ids::take_tag([take]);
                    renames.extend(event_dsp::ids::renames(&events, &tag));
                }
                if renames.is_empty() {
                    EditOutcome::default()
                } else {
                    editing_only(vec![EditingAction::RenameEvents { id: group.id, renames }])
                }
            }
            EditRequest::Bench {
                from, list, repeat, keep, ..
            } => {
                let mut report = editing::Report::default();
                let mut last = EditOutcome::default();
                for n in 0..*repeat {
                    let t = Instant::now();
                    let (stage, step) = match from {
                        BenchFrom::Nothing => (
                            "detect",
                            EditRequest::Detect {
                                group: group.id,
                                span: None,
                                classes: Vec::new(),
                                all_takes: false,
                                settings: editing::DetectPatch::default(),
                            },
                        ),
                        BenchFrom::Events => (
                            "quantize",
                            EditRequest::QuantizeEvents {
                                group: group.id,
                                place: editing::Where::everywhere(),
                                settings: editing::Patch::default(),
                                lock: None,
                                plan: Vec::new(),
                            },
                        ),
                        BenchFrom::Targets => (
                            "apply",
                            EditRequest::Apply {
                                group: group.id,
                                decisions: editing::request::Decisions::default(),
                                list: list.clone(),
                            },
                        ),
                    };
                    last = self.work(song, &step, work)?;
                    timed(&mut report, &format!("{stage} {}", n + 1), t);
                }
                if *keep {
                    last.report = report;
                    last
                } else {
                    EditOutcome {
                        report,
                        ..EditOutcome::default()
                    }
                }
            }
            EditRequest::Plan {
                place, settings, apply, ..
            } => {
                let (request, plan) = written::plan(song, &group, place, settings, Base::Now)?;
                work.step()?;
                let mut outcome = if *apply {
                    let (edit, kept) = cut::settled(
                        song,
                        &group,
                        &group.settings,
                        written::decisions(&plan),
                        Base::Now,
                        &BTreeSet::new(),
                        &BTreeMap::new(),
                    );
                    let mut made = cut::cut(song, &group, &group.settings, &edit, Base::Now, &mut ids)?;
                    made.report.notes.extend(kept);
                    made
                } else {
                    EditOutcome::default()
                };
                outcome.report.events = request.hits.len() as u32;
                outcome.report.plan = Some(plan);
                outcome
            }
            EditRequest::GridFromNotes { span, .. } => written::grid_from_notes(song, &group, *span)?,
            EditRequest::FindZones { span, .. } => written::find_zones(song, &group, *span),
            EditRequest::Stretch { id, to, .. } => {
                let event = group
                    .event(id)
                    .ok_or_else(|| editing::EditingError::NoSuchEvent { id: id.clone() })?;
                let playing = song.playing(&group);
                let Some(now) = playing.plays(event) else {
                    return Err(editing::EditingError::NoSuchEvent { id: id.clone() }.into());
                };
                if let Some(leader) = rides(&group, &playing, event) {
                    return Err(RequestError::Refused {
                        why: format!("{} goes where {} goes: stretch to that one", id.0, leader.0),
                    });
                }
                let mut edit = Edit::default();
                edit.targets.insert(id.0.clone(), to.from(now));
                let mut outcome = cut::cut_with(song, &group, &group.settings, &edit, Base::Now, true, &mut ids)?;
                // A slice drawn slower than a tenth of its speed is refused,
                // as a delete's draw is: nothing is changed.
                if let Some((slowest, _)) = outcome.report.rates.filter(|(lo, _)| *lo < cut::SLOWEST) {
                    return Err(RequestError::RateOutOfRange { rate: slowest });
                }
                outcome.editing.push(EditingAction::SetPlaced {
                    id: group.id,
                    placed: edit.targets.iter().map(|(id, at)| (EventId(id.clone()), Some(*at))).collect(),
                });
                outcome
            }
        };
        if !outcome.notes.is_empty() || rewritten.is_some() {
            outcome
                .items
                .extend(written(song, &group, &outcome.notes, rewritten.as_ref(), &mut ids));
            outcome
                .report
                .notes
                .push(format!("{} notes written as a MIDI item on each track named", outcome.notes.len()));
        } else {
            if follow::any_written(&song.items) && !outcome.is_empty() {
                let along = follow::follow(song, &song.after(&outcome)?, &group);
                outcome.items.extend(along);
            }
        }
        editing::standing::remember(song, &group, &mut outcome);
        work.step()?;
        timed(&mut outcome.report, "total", started);
        Ok(outcome)
    }
}

/// The markers `edit` takes away gone from the group, so the next quantize
/// finds none there.
fn markers_gone(group: &EditGroup, edit: &Edit) -> Option<EditingAction> {
    let ids: Vec<EventId> = edit.remove.iter().cloned().map(EventId).collect();
    (!ids.is_empty()).then_some(EditingAction::RemoveEditEvents { id: group.id, ids })
}

/// What `event` rides, when that plays and is no quieter: it moves with that
/// alone (the solve's rule).
fn rides<'e>(group: &EditGroup, playing: &editing::Playing, event: &'e editing::Event) -> Option<&'e EventId> {
    let leader = &event.ride.as_ref()?.leader;
    group
        .event(leader)
        .filter(|leads| leads.peak_db >= event.peak_db && playing.plays(leads).is_some())?;
    Some(leader)
}

/// The pitches `classes` (every class of the group's hits and mics when
/// none) are written on, now or by the preset before a hand mapped them
/// elsewhere, but for those another class is written on.
fn pitches_of(group: &EditGroup, classes: &[ClassLabel]) -> BTreeSet<u8> {
    let events = group.events.iter().map(|e| &e.class);
    let all: BTreeSet<&ClassLabel> = events.chain(group.tracks.iter().flat_map(|t| &t.classes)).collect();
    let asked = |class: &&ClassLabel| classes.is_empty() || classes.contains(class);
    let others: BTreeSet<u8> = all
        .iter()
        .filter(|class| !asked(class))
        .filter_map(|class| group.note_of(class))
        .collect();
    all.iter()
        .copied()
        .chain(classes)
        .filter(asked)
        .flat_map(|class| [group.note_of(class), group.preset.class(class).and_then(|spec| spec.note)])
        .flatten()
        .map(|pitch| pitch.min(127))
        .filter(|pitch| !others.contains(pitch))
        .collect()
}

/// Generated notes as a MIDI item on each track they're for, from the
/// song's start (positions in the project's beats, 960 ticks a quarter).
/// What was written there from this group before is written again: the notes
/// of these pitches (and, on the track `rewritten` names, of its pitches)
/// are replaced, and everything else about its items (other notes, name,
/// colour, lane) stays.
fn written(
    song: &Song,
    group: &EditGroup,
    notes: &[editing::GeneratedNote],
    rewritten: Option<&(track::TrackId, BTreeSet<u8>)>,
    ids: &mut Ids,
) -> Vec<item::ItemAction> {
    let ticks = |at: f64| follow::ticks(song, at);
    let mut by_track: BTreeMap<track::TrackId, Vec<&editing::GeneratedNote>> = BTreeMap::new();
    for note in notes {
        by_track.entry(note.track).or_default().push(note);
    }
    if let Some((track, _)) = rewritten {
        by_track.entry(*track).or_default();
    }
    let mut out = Vec::new();
    for (track, notes) in by_track {
        let asked = rewritten
            .filter(|(on, _)| *on == track)
            .into_iter()
            .flat_map(|(_, pitches)| pitches.iter().copied());
        let again: BTreeSet<u8> = notes.iter().map(|note| note.pitch.min(127)).chain(asked).collect();
        let mut before: Vec<(&item::Item, midi_item::MidiItem)> = song
            .items
            .on(track)
            .filter(|item| follow::is_written_from(group, item))
            .filter_map(|item| Some((item, midi_item::MidiItem::of(item)?)))
            .collect();
        for (_, content) in &mut before {
            content.notes.retain(|_, note| !again.contains(&note.pitch));
            let kept: BTreeSet<midi_item::NoteId> = content.notes.keys().copied().collect();
            content.notation.retain(|id, _| kept.contains(id));
            content.events.retain(|_, event| match event.body {
                midi_item::Body::Expression { note, .. } => kept.contains(&note),
                _ => true,
            });
        }
        // The one whose beats are the song's is written into. One that was
        // moved or cut since keeps what else it holds.
        let in_place = before.iter().position(|(item, _)| follow::is_in_place(item));
        let at = in_place.filter(|_| !notes.is_empty());
        let into = at.map(|at| before.remove(at));
        for (item, content) in before {
            let id = item.id;
            out.push(if content.notes.is_empty() && content.events.is_empty() {
                item::ItemAction::RemoveItem { id }
            } else {
                let data = content.write_into(&item.data);
                item::ItemAction::SetItemData { id, data }
            });
        }
        if notes.is_empty() {
            continue;
        }
        let end = notes.iter().map(|n| n.at + n.length).fold(0.0, f64::max) + 1.0;
        let add = |content: &mut midi_item::MidiItem| {
            let next = content.notes.keys().map(|id| id.0 + 1).max().unwrap_or(0);
            for (id, note) in (next..).zip(&notes) {
                let start = ticks(note.at).max(0);
                let length = (ticks(note.at + note.length.max(0.001)) - start).max(1);
                content.notes.insert(
                    midi_item::NoteId(id),
                    midi_item::Note::new(start, length, note.pitch.min(127), note.velocity.clamp(1, 127)),
                );
            }
        };
        if let Some((item, mut content)) = into {
            let was = content.clone();
            add(&mut content);
            let longer = follow::lengthened(song, item, &was, &mut content);
            let pitches = follow::pitches_in(item, &was).union(&again).copied().collect();
            let data = follow::with_pitches(content.write_into(&item.data), &pitches);
            out.push(item::ItemAction::SetItemData { id: item.id, data });
            out.extend(longer);
        } else {
            let mut content = midi_item::MidiItem::default();
            add(&mut content);
            let mut item = content.item(ids.take(), track, 0.0, end);
            let mark = KindValue::Number(group.id.0 as f64);
            item.data.insert(follow::WRITTEN_FROM.to_string(), mark);
            item.data = follow::with_pitches(item.data, &again);
            out.push(item::ItemAction::AddItem { item });
        }
    }
    out
}

/// The mics recorded in the kit's folder that aren't of the kit: they stay
/// as they are while it moves, and flam against it.
fn left_beside(song: &Song, group: &EditGroup) -> Option<String> {
    let folder = edit_classes_dsp::kit::folder_of(group, &song.tracks).filter(|_| group.preset.name == "drums")?;
    let recorded = |track| {
        song.items.on(track).any(|item| editing::service::source_of(item).is_some())
            && song.editing.groups().iter().all(|other| !other.has(track))
    };
    let mics = edit_classes_dsp::kit::joining(group, &song.tracks, folder, &recorded);
    let names: Vec<&str> = mics
        .iter()
        .filter_map(|mic| Some(song.tracks.get(mic.track)?.name.as_str()))
        .collect();
    (!names.is_empty()).then(|| {
        let names = names.join(", ");
        format!("not moved, as the kit doesn't have them: {names} (set_group_tracks adds a track, set_up_lanes gives it its lanes)")
    })
}

/// The group's hits as they're heard, not as they were recorded: each at
/// every place it plays, and none that was taken away.
fn as_heard(song: &Song, group: &EditGroup) -> Vec<editing::Event> {
    let playing = song.playing(group);
    let places = |event: &editing::Event| {
        let event = event.clone();
        let heard = playing.heard(&event).into_iter();
        heard.map(move |at| editing::Event { at, ..event.clone() }).collect::<Vec<_>>()
    };
    group.events.iter().flat_map(places).collect()
}

/// Each class's events evened out toward their median, as gain changes on
/// its source tracks. The host writes them with the rest of the step.
fn level(
    song: &Song,
    group: &EditGroup,
    place: &editing::Where,
    classes: &[ClassLabel],
    consistency: Option<f64>,
    range_db: f64,
    whole_song: bool,
) -> Result<EditOutcome, RequestError> {
    let preset = if group.preset.name == "drums" {
        event_dsp::level::LevelPreset::drums()
    } else {
        event_dsp::level::LevelPreset::plain()
    };
    let mut spans: Vec<(f64, f64)> = quantize::reached_by(song, place)?.iter().map(|s| (s.from, s.to)).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let events = as_heard(song, group);
    let asked: Vec<ClassLabel> = if classes.is_empty() {
        let mut all: Vec<ClassLabel> = group.events.iter().map(|e| e.class.clone()).collect();
        all.sort();
        all.dedup();
        all
    } else {
        classes.to_vec()
    };
    let till = detect::extent(song, group).map_or(0.0, |(_, end)| end);
    let mut outcome = EditOutcome::default();
    for class in asked {
        let ride = preset.ride_for(&group.preset, &class, consistency, Some(range_db));
        // Each stretch by itself: what is after one keeps its level.
        let everywhere = [(&[][..], till)];
        let stretches: Vec<_> = event_dsp::key_from_events::merged(&spans);
        let each = stretches.iter().map(|span| (std::slice::from_ref(span), span.1));
        for (within, till) in everywhere.into_iter().filter(|_| spans.is_empty()).chain(each) {
            let Some(leveled) = event_dsp::level::level_class(&events, &class, &ride, preset.around, whole_song, within) else {
                continue;
            };
            for track in group.sources(&class).filter(|t| !t.key) {
                outcome.levels.extend(event_dsp::level::changes(track.track, &leveled.curve, till));
            }
            outcome.report.moved += leveled.moved.raised + leveled.moved.lowered;
        }
    }
    Ok(outcome)
}

impl EditingEngine {
    /// [`Editor::edit`], shown as `called` while it's worked out.
    fn edit_called(&self, called: String, song: &Song, request: &EditRequest) -> Result<EditOutcome, RequestError> {
        request.check(&song.editing)?;
        let every = matches!(request, EditRequest::Detect { all_takes: true, .. });
        let mut work = Work::start(self.jobs.as_ref(), called, if every { 0 } else { 2 });
        if !every {
            work.step()?;
        } else {
            work.total = 2;
        }
        let Some((mut outcome, song)) = self.with_takes_in(song, request)? else {
            return self.work(song, request, &mut work);
        };
        let done = self.work(&song, request, &mut work)?;
        outcome.comping.extend(done.comping);
        outcome.tracks.extend(done.tracks);
        outcome.items.extend(done.items);
        outcome.editing.extend(done.editing);
        let notes = std::mem::take(&mut outcome.report.notes);
        outcome.report = done.report;
        outcome.report.notes.splice(0..0, notes);
        Ok(outcome)
    }
}

impl Editor for EditingEngine {
    fn edit(&self, song: Song, request: EditRequest) -> Result<EditOutcome, RequestError> {
        let called = label(&song, &request);
        self.edit_called(called, &song, &request)
    }

    fn read(&self, song: Song, query: EditQuery) -> Result<EditAnswer, RequestError> {
        if let Some(answer) = read_document(&song, &query) {
            return answer;
        }
        let group = |id: editing::EditGroupId| song.group(id).cloned();
        match query {
            EditQuery::Explain {
                group: id,
                id: event,
                at,
                class,
                window_ms,
                points,
            } => {
                let group = group(id)?;
                let at = match (&event, at) {
                    (Some(event), _) => group.event(event).map_or(0.0, |e| e.at),
                    (None, Some(at)) => class.as_ref().map_or(at, |c| detect::recorded_at(&song, &group, c, at)),
                    (None, None) => return Err(RequestError::NothingNamed),
                };
                let heard = comps::as_cut(&song, &group);
                Ok(EditAnswer::Explain(detect::explain(
                    &self.media,
                    &heard,
                    heard.group(id)?,
                    event,
                    at,
                    window_ms.unwrap_or(40.0),
                    points.unwrap_or(120),
                )?))
            }
            EditQuery::Fundamental {
                group: id,
                class,
                sources,
                band_hz,
                ..
            } => {
                let heard = comps::as_cut(&song, &group(id)?);
                Ok(EditAnswer::Fundamental(detect::fundamental(
                    &self.media,
                    &heard,
                    heard.group(id)?,
                    &class,
                    &sources,
                    band_hz,
                )?))
            }
            EditQuery::Judge {
                group: id,
                place,
                settings,
                kinds,
                limit,
            } => {
                let group = group(id)?;
                let settings = group.settings.with(&settings);
                let lines = judge::lines(&self.media, &song, &group, &settings)?;
                let against = judge::Against {
                    place: &place,
                    settings: &settings,
                    lines: &lines,
                };
                Ok(EditAnswer::Judge(judge::judge(&song, &group, &against, &kinds, limit)?))
            }
            EditQuery::NoHit { group: id, span, limit } => {
                Ok(EditAnswer::NoHit(no_hit::no_hit(&self.media, &song, &group(id)?, span, limit)?))
            }
            EditQuery::Preview {
                request,
                items,
                limit,
                moves,
            } => {
                // A mic with no lanes yet has them before it's cut.
                let bare = song.group(request.group())?.tracks.iter().any(|t| t.lanes.is_none());
                let song = if bare && matches!(*request, EditRequest::QuantizeEvents { .. }) {
                    let lanes = EditRequest::SetUpLanes {
                        group: request.group(),
                        reset: false,
                    };
                    song.after(&self.edit(song.clone(), lanes)?)?
                } else {
                    song
                };
                let song = self.with_takes_in(&song, &request)?.map_or(song, |(_, song)| song);
                // Nothing is made of it: it isn't to read as if it were.
                let called = format!("Preview of {}", label(&song, &request));
                let outcome = self.edit_called(called, &song, &request)?;
                let group = song.group(request.group()).cloned()?;
                let (place, patch) = judge::terms(&request);
                let settings = group.settings.with(&patch);
                let lines = judge::lines(&self.media, &song, &group, &settings)?;
                let against = judge::Against {
                    place: &place,
                    settings: &settings,
                    lines: &lines,
                };
                Ok(EditAnswer::Preview(judge::preview(
                    &song, &group, outcome, &against, items, limit, moves,
                )?))
            }
            EditQuery::Review {
                group: id,
                place,
                fills,
                limit,
            } => written::review(&song, &group(id)?, &place, fills, limit),
            EditQuery::Compare {
                group: id,
                class,
                span,
                window_ms,
                limit,
            } => written::compare(&song, &group(id)?, &class, span, window_ms, limit),
            EditQuery::Groove {
                group: id,
                place,
                triplets,
            } => written::groove(&song, &group(id)?, &place, triplets),
            EditQuery::NotesInStep { group: id, track, span } => Ok(written::notes_in_step(&song, &group(id)?, track, span)),
            EditQuery::WrittenNotes {
                group: id,
                written: which,
                span,
                page,
            } => written::written_notes(&song, &group(id)?, &which, span, page),
            _ => unreachable!("the document answers every other read"),
        }
    }
}

/// What `request` is shown as while it's worked out: what it does, and of
/// which tracks (`Hits, Drums`).
fn label(song: &Song, request: &EditRequest) -> String {
    let folder = match request {
        EditRequest::SetUpKit { folder, .. } => folder.and_then(|folder| song.tracks.get(folder)).map(|track| &track.name),
        _ => song.group(request.group()).ok().map(|group| &group.name),
    };
    request.called_on(folder.map_or("", String::as_str))
}

#[cfg(test)]
mod tests;
