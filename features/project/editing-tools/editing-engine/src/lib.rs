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
//!   zones, plan and the tempo map's grid (`quantize-dsp` for locked runs).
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

pub mod audio;
pub mod comps;
pub mod cut;
pub mod detect;
pub mod quantize;
pub mod written;

use std::{collections::BTreeMap, time::Instant};

use editing::{
    ClassLabel, EditAnswer, EditGroup, EditOutcome, EditQuery, EditRequest, EditingAction, Editor, EventId, RequestError, Song, Span,
    request::{BenchFrom, Fix, FixTo},
    service::read_document,
};
use jobs::{JobId, Jobs as _, JobsRef};
use media::MediaStoreRef;
use slip_dsp::{
    fixes::{FixKind, To},
    solve::Edit,
};

use crate::cut::{Base, Ids};

/// The action names this engine doesn't work out yet, each with what it
/// waits on. Every other `edit.*` and `edit_read.*` name is served.
pub const WAITING: &[(&str, &str)] = &[(
    "edit.stretch",
    "a stretch plays the slices either side of an event at rates other than 1, and the audio item player leaves an item at any rate but 1 silent (audio-item-player: 'until stretch'); the stretch around an event (old daw-view/src/stretch.rs:99 stretch_around) isn't ported either",
)];

/// Why a name in [`WAITING`] waits.
#[must_use]
pub fn waiting(name: &str) -> Option<&'static str> {
    WAITING.iter().find(|(n, _)| *n == name).map(|(_, why)| *why)
}

fn not_yet(name: &str) -> RequestError {
    RequestError::NotYet {
        why: waiting(name).unwrap_or("not built").to_string(),
    }
}

/// The editing engine.
#[derive(Clone)]
pub struct EditingEngine {
    media: MediaStoreRef,
    jobs: Option<JobsRef>,
}

impl EditingEngine {
    /// An engine hearing audio through `media`.
    #[must_use]
    pub fn new(media: MediaStoreRef) -> EditingEngine {
        EditingEngine { media, jobs: None }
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
        let (Some(jobs), Some(id)) = (self.jobs, self.id) else {
            return Ok(());
        };
        if jobs.is_cancelled(id) {
            return Err(RequestError::Cancelled);
        }
        self.done += 1;
        let _ = jobs.progress(id, self.done, self.total);
        Ok(())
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
    /// Detect, as [`EditRequest::Detect`] asks.
    fn detect(
        &self,
        song: &Song,
        group: &EditGroup,
        span: Option<Span>,
        classes: &[ClassLabel],
        patch: &editing::DetectPatch,
    ) -> Result<EditOutcome, RequestError> {
        let found = detect::detect(&self.media, song, group, span, classes, group.detect.with(patch))?;
        let mut outcome = editing_only(vec![found]);
        if let Some(EditingAction::ReplaceFound { events, .. }) = outcome.editing.first() {
            outcome.report.events = events.len() as u32;
        }
        Ok(outcome)
    }

    /// Quantize: targets, then the cut.
    fn quantize(
        &self,
        song: &Song,
        group: &EditGroup,
        asked: &quantize::Asked<'_>,
        base: Base,
        ids: &mut Ids,
    ) -> Result<EditOutcome, RequestError> {
        let strokes = cut::strokes(song, group, base);
        let targets = quantize::targets(song, group, &strokes, asked)?;
        let settings = group.settings.with(asked.patch);
        let edit = Edit {
            targets: targets.targets,
            ..Edit::default()
        };
        let mut outcome = cut::cut(song, group, &settings, &edit, base, ids)?;
        outcome.report.notes.extend(targets.notes);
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

    fn work(&self, song: &Song, request: &EditRequest, work: &mut Work<'_>) -> Result<EditOutcome, RequestError> {
        let group = group(song, request)?;
        let mut ids = Ids::of(song);
        let started = Instant::now();
        let mut outcome = match request {
            EditRequest::SetUpLanes { reset, .. } => cut::set_up_lanes(song, &group, *reset, &mut ids),
            EditRequest::MarkKinds { .. } => editing_only(editing::service::kinds_marked(song, &group)),
            EditRequest::Detect {
                span, classes, settings, ..
            } => {
                let found = self.detect(song, &group, *span, classes, settings)?;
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
                let at = detect::snapped(&self.media, song, &group, class, recorded, *snap)?;
                editing_only(vec![EditingAction::AddEvent {
                    id: group.id,
                    event: detect::by_hand(class, at, note),
                }])
            }
            EditRequest::Apply { decisions, list, .. } => {
                let mut edit = Edit::from_decisions(decisions);
                if let Some(list) = list {
                    let strokes = cut::strokes(song, &group, Base::Now);
                    let matched = slip_dsp::list::match_list(&slip_dsp::list::EditList::from_contract(list), &strokes);
                    edit.targets.extend(matched.targets);
                }
                cut::cut(song, &group, &group.settings, &edit, Base::Now, &mut ids)?
            }
            EditRequest::Fix { fixes, .. } => {
                let edit = Self::fix(song, &group, fixes)?;
                cut::cut(song, &group, &group.settings, &edit, Base::Now, &mut ids)?
            }
            EditRequest::QuantizeEvents {
                place,
                settings,
                lock,
                plan,
                ..
            } => {
                let asked = quantize::Asked {
                    place,
                    patch: settings,
                    lock: lock.as_ref(),
                    plan,
                    keep_manual: false,
                };
                self.quantize(song, &group, &asked, Base::Now, &mut ids)?
            }
            EditRequest::Requantize { plan, keep_manual, .. } => {
                let steps = plan.clone().unwrap_or_else(|| group.plan.clone());
                let asked = quantize::Asked {
                    place: &editing::Where::everywhere(),
                    patch: &editing::Patch::default(),
                    lock: None,
                    plan: &steps,
                    keep_manual: *keep_manual,
                };
                let mut outcome = self.quantize(song, &group, &asked, Base::Recorded, &mut ids)?;
                if let Some(steps) = plan {
                    outcome.editing.push(EditingAction::SetPlan {
                        id: group.id,
                        steps: steps.clone(),
                    });
                }
                outcome
            }
            EditRequest::Revert { place, hold, .. } => {
                let spans = song.spans(place)?;
                let mut outcome = EditOutcome {
                    items: cut::revert(song, &group, &spans, group.settings.xfade_ms / 1000.0, &mut ids),
                    ..EditOutcome::default()
                };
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
                for id in named {
                    let event = group
                        .event(id)
                        .ok_or_else(|| editing::EditingError::NoSuchEvent { id: id.clone() })?;
                    let Some(now) = song.plays(&group, event) else { continue };
                    let goes = to.from(now);
                    edit.targets
                        .insert(id.0.clone(), if *snap { quantize::snap(song, goes) } else { goes });
                }
                let mut outcome = cut::cut(song, &group, &group.settings, &edit, Base::Now, &mut ids)?;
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
            EditRequest::RemoveSpan { span, tracks, .. } => EditOutcome {
                items: cut::remove_span(song, &group, *span, tracks, &mut ids),
                ..EditOutcome::default()
            },
            EditRequest::Level {
                place,
                classes,
                consistency,
                range_db,
                whole_song,
                ..
            } => level(song, &group, place, classes, *consistency, *range_db, *whole_song)?,
            EditRequest::EventsToNotes { track, classes, .. } => {
                let events: Vec<editing::Event> = group
                    .events
                    .iter()
                    .filter(|e| classes.is_empty() || classes.contains(&e.class))
                    .cloned()
                    .collect();
                let plays = |at: f64| {
                    group
                        .events
                        .iter()
                        .find(|e| (e.at - at).abs() < 1e-9)
                        .and_then(|e| song.plays(&group, e))
                        .unwrap_or(at)
                };
                EditOutcome {
                    notes: event_dsp::notes::events_to_notes(&events, *track, |c| group.note_of(c), plays),
                    ..EditOutcome::default()
                }
            }
            EditRequest::KeyFromEvents { classes, .. } => {
                let mut notes = Vec::new();
                let asked: Vec<ClassLabel> = if classes.is_empty() {
                    group.tracks.iter().filter(|t| t.key).flat_map(|t| t.classes.clone()).collect()
                } else {
                    classes.clone()
                };
                for class in asked {
                    let Some(key) = group.sources(&class).find(|t| t.key) else {
                        continue;
                    };
                    let Some(at) = event_dsp::key_from_events::dead_key_events(&group.events, &class.0) else {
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
                let (request, plan) = written::plan(song, &group, place, settings)?;
                work.step()?;
                let mut outcome = if *apply {
                    cut::cut(song, &group, &group.settings, &written::decisions(&plan), Base::Now, &mut ids)?
                } else {
                    EditOutcome::default()
                };
                outcome.report.events = request.hits.len() as u32;
                outcome.report.plan = Some(plan);
                outcome
            }
            EditRequest::GridFromNotes { span, .. } => written::grid_from_notes(song, &group, *span)?,
            EditRequest::FindZones { span, .. } => written::find_zones(song, &group, *span),
            EditRequest::Stretch { .. } => return Err(not_yet("edit.stretch")),
        };
        if !outcome.notes.is_empty() {
            outcome.items.extend(written(song, &outcome.notes, &mut ids));
            outcome.report.notes.push(format!(
                "{} notes written as a new MIDI item on each track named",
                outcome.notes.len()
            ));
        }
        work.step()?;
        timed(&mut outcome.report, "total", started);
        Ok(outcome)
    }
}

/// Generated notes as a new MIDI item on each track they're for, from the
/// song's start (positions in the project's beats, 960 ticks a quarter).
fn written(song: &Song, notes: &[editing::GeneratedNote], ids: &mut Ids) -> Vec<item::ItemAction> {
    let ticks = |at: f64| (song.tempo.beats_at(time::Seconds(at)).0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64;
    let mut by_track: BTreeMap<track::TrackId, Vec<&editing::GeneratedNote>> = BTreeMap::new();
    for note in notes {
        by_track.entry(note.track).or_default().push(note);
    }
    by_track
        .into_iter()
        .map(|(track, notes)| {
            let mut content = midi_item::MidiItem::new();
            for (n, note) in notes.iter().enumerate() {
                let start = ticks(note.at).max(0);
                let length = (ticks(note.at + note.length.max(0.001)) - start).max(1);
                content.notes.insert(
                    midi_item::NoteId(n as u64 + 1),
                    midi_item::Note::new(start, length, note.pitch.min(127), note.velocity.clamp(1, 127)),
                );
            }
            let end = notes.iter().map(|n| n.at + n.length).fold(0.0, f64::max) + 1.0;
            item::ItemAction::AddItem {
                item: content.item(ids.take(), track, 0.0, end),
            }
        })
        .collect()
}

/// Each class's events evened out toward their median, as gain changes on
/// its source tracks (reported: `item` has no take volume envelope to
/// write them on yet).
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
    let within: Vec<(f64, f64)> = song.spans(place)?.iter().map(|s| (s.from, s.to)).collect();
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
        let Some(leveled) = event_dsp::level::level_class(&group.events, &class, &ride, preset.around, whole_song, &within) else {
            continue;
        };
        for track in group.sources(&class).filter(|t| !t.key) {
            outcome.levels.extend(event_dsp::level::changes(track.track, &leveled.curve, till));
        }
        outcome.report.moved += leveled.moved.raised + leveled.moved.lowered;
    }
    outcome
        .report
        .notes
        .push("computed, not written: an item has no take volume envelope to write a leveling on yet".into());
    Ok(outcome)
}

impl Editor for EditingEngine {
    fn edit(&self, song: Song, request: EditRequest) -> Result<EditOutcome, RequestError> {
        request.check(&song.editing)?;
        let label = format!("Editing: {}", serde_name(&request));
        let mut work = Work::start(self.jobs.as_ref(), label, 2);
        work.step()?;
        self.work(&song, &request, &mut work)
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
                Ok(EditAnswer::Explain(detect::explain(
                    &self.media,
                    &song,
                    &group,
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
            } => Ok(EditAnswer::Fundamental(detect::fundamental(
                &self.media,
                &song,
                &group(id)?,
                &class,
                &sources,
                band_hz,
            )?)),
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

/// A request's name as it is sent (`quantize_events`).
fn serde_name(request: &EditRequest) -> String {
    serde_json::to_value(request)
        .ok()
        .and_then(|v| v.get("action").and_then(|a| a.as_str()).map(str::to_string))
        .unwrap_or_default()
}
