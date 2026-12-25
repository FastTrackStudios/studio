//! Hears takes and plays them tuned: the vocal tuning contract's
//! [`Tuner`], on the engine's media.
//!
//! A recording is heard once (its pitch and every period of the voice,
//! [`Heard`]) on a thread of its own, at the file's own rate, and kept; a
//! take tuned is a [`Plan`] over that, quick to make at every edit, which
//! the item player reads on the audio thread. Until a recording has been
//! heard its item plays as recorded, and whoever follows is woken. What was
//! heard is kept beside the recording's peaks ([`kept`]), and read from
//! there when the song is opened again.
//!
//! On the web there are no threads to give it: a recording is heard where
//! it's asked for.

mod kept;
mod recording;

use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use audio_item::AudioItem;
use item::{ItemId, Items};
use jobs::{Jobs as _, JobsRef};
use media::{MediaId, MediaStoreRef};
use vocal_tuning::{
    Curve, Listed, Measured, Note, Scale, Snap, TunedTake, Tuner, TunerError, Tuning, TuningAction, TuningAnswer, TuningError, TuningQuery,
    TuningRequest, best_scale, note_name, propose,
};
use vocal_tuning_dsp::{CURVE_HOP, Heard, Plan, measure};

use crate::{kept::Kept, recording::Recording};

/// How long a recording that couldn't be read is left before it's tried
/// again (a file copied or synced in afterwards is heard from then).
const RETRY: Duration = Duration::from_secs(5);

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Hears takes on a thread of its own, one after another.
pub struct TakeTuner {
    shared: Arc<Shared>,
}

struct Shared {
    media: MediaStoreRef,
    jobs: Option<JobsRef>,
    state: Mutex<State>,
    /// Told each time a recording has been heard.
    changed: Condvar,
    wakes: Mutex<Vec<Wake>>,
    ended: AtomicU64,
    /// Whether it's been said that what's heard can't be kept.
    unkept: AtomicBool,
    /// Whether what's heard is kept beside its recording.
    keeps: bool,
}

#[derive(Default)]
struct State {
    known: HashMap<MediaId, Known>,
    /// What's still to hear, the one being heard first.
    waiting: VecDeque<MediaId>,
    /// Whether a thread is hearing them.
    working: bool,
    /// Which project's recordings these are: one heard for the last is let go.
    folder: String,
    /// The plans being played, by what they're of: each recording by where
    /// it is ([`place`]).
    plans: Vec<(MediaId, u32, Tuning, Weak<Plan>)>,
}

#[derive(Clone)]
enum Known {
    Heard(Arc<Heard>),
    /// Tried then; the web has no clock here, and tries at every asking.
    Unreadable {
        why: String,
        tried: Option<Instant>,
    },
}

impl TakeTuner {
    pub fn new(media: MediaStoreRef) -> TakeTuner {
        TakeTuner::with(media, None, true)
    }

    /// Listening shown among `jobs`.
    pub fn with_jobs(media: MediaStoreRef, jobs: JobsRef) -> TakeTuner {
        TakeTuner::with(media, Some(jobs), true)
    }

    /// [`with_jobs`](Self::with_jobs), writing nothing near the recordings:
    /// what's kept beside them is read, what's heard now is kept in memory.
    pub fn writing_nothing(media: MediaStoreRef, jobs: JobsRef) -> TakeTuner {
        TakeTuner::with(media, Some(jobs), false)
    }

    fn with(media: MediaStoreRef, jobs: Option<JobsRef>, keeps: bool) -> TakeTuner {
        let shared = Shared {
            media,
            jobs,
            state: Mutex::default(),
            changed: Condvar::new(),
            wakes: Mutex::default(),
            ended: AtomicU64::new(0),
            unkept: AtomicBool::new(false),
            keeps,
        };
        TakeTuner { shared: Arc::new(shared) }
    }

    /// `source` heard, waiting for it.
    fn heard(&self, source: &MediaId) -> Result<Arc<Heard>, TunerError> {
        let mut state = self.shared.state();
        // Asked for by a person: a file that couldn't be read is tried again.
        if matches!(state.known.get(source), Some(Known::Unreadable { .. })) {
            state.known.remove(source);
        }
        loop {
            match state.known.get(source) {
                Some(Known::Heard(heard)) => return Ok(heard.clone()),
                Some(Known::Unreadable { why, .. }) => return Err(TunerError::Unreadable { why: why.clone() }),
                None => {}
            }
            state = self.shared.ask(source, state);
            if !state.known.contains_key(source) {
                state = self.shared.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    /// The take `id` plays: its recording, and its tuning if it has been
    /// analysed.
    fn analysed(&self, items: &Items, id: ItemId) -> Result<(MediaId, Tuning), TunerError> {
        let (source, tuning) = take_of(items, id)?;
        Ok((source, tuning.ok_or(TuningError::NotAnalysed { id })?))
    }

    fn analyse(&self, items: &Items, ids: &[ItemId], again: bool) -> Result<Vec<TuningAction>, TunerError> {
        // Every item is looked at before any is listened to.
        let takes = ids
            .iter()
            .map(|id| take_of(items, *id).map(|(source, tuning)| (*id, source, tuning)))
            .collect::<Result<Vec<_>, _>>()?;
        let wanted = takes.into_iter().filter(|(_, _, tuning)| again || tuning.is_none());
        let (mut heard, mut without) = (Vec::new(), None);
        for (id, source, _) in wanted {
            match self.heard(&source).map(|heard| heard.notes()) {
                Ok(notes) if notes.is_empty() => without = without.or(Some(TunerError::NothingSung { id })),
                Ok(notes) => heard.push(TuningAction::SetTunedNotes { id, notes }),
                Err(why) => without = without.or(Some(why)),
            }
        }
        // One silent or missing take among others is no reason to leave the others.
        match without {
            Some(why) if heard.is_empty() => Err(why),
            _ => Ok(heard),
        }
    }

    /// The take at its recording's own rate: the recording, and it tuned.
    fn rendered(&self, source: &MediaId, tuning: &Tuning) -> Result<(Recording, Recording), TunerError> {
        let recording = Recording::read(&self.shared.media, source).map_err(|why| TunerError::Unreadable { why })?;
        let plan = Plan::new(&*self.heard(source)?, tuning);
        let channels = match tuning.is_heard() {
            true => recording.channels.iter().map(|channel| plan.render_whole(channel)).collect(),
            false => recording.channels.clone(),
        };
        let tuned = Recording {
            rate: recording.rate,
            channels,
        };
        Ok((recording, tuned))
    }

    /// `tuning` over what was `heard` in the recording at `place`.
    fn plan(&self, heard: &Heard, place: MediaId, tuning: Tuning, rate: u32) -> Arc<Plan> {
        let plan = Arc::new(Plan::new(&heard.at_rate(f64::from(rate)), &tuning));
        self.shared.state().plans.push((place, rate, tuning, Arc::downgrade(&plan)));
        plan
    }

    fn measure(&self, source: &MediaId, tuning: &Tuning) -> Result<TuningAnswer, TunerError> {
        let (recording, tuned) = self.rendered(source, tuning)?;
        let (before, after) = (recording.voice(), tuned.voice());
        let heard = Heard::listen(&after, f64::from(tuned.rate));
        let notes: Vec<Measured> = measure::landed(tuning, &heard)
            .iter()
            .map(|landed| Measured {
                note: landed.note,
                asked: landed.asked,
                heard: landed.heard,
                off: landed.off(),
            })
            .collect();
        let mut off: Vec<f64> = notes.iter().map(|note| note.off.abs()).collect();
        off.sort_by(f64::total_cmp);
        let colour = measure::colour(&before, &after, f64::from(tuned.rate), |at| heard.pitch_at(at).is_some());
        Ok(TuningAnswer::Measured {
            median: off.get(off.len() / 2).copied().unwrap_or(0.0),
            most: off.last().copied().unwrap_or(0.0),
            notes,
            colour,
        })
    }
}

/// What audio item `id` plays, and its tuning if it has been analysed.
fn take_of(items: &Items, id: ItemId) -> Result<(MediaId, Option<Tuning>), TunerError> {
    let item = items.get(id).ok_or(TuningError::NoSuchItem { id })?;
    let audio = (item.kind == audio_item::KIND)
        .then(|| AudioItem::from_data(&item.data))
        .flatten()
        .ok_or(TuningError::NotAudio { id })?;
    Ok((audio.source, Tuning::from_data(&item.data)))
}

fn listed(note: &Note) -> Listed {
    let cents = |pitch: f64| (pitch - pitch.round()) * 100.0;
    let plays_at = note.pitch();
    Listed {
        note: *note,
        name: note_name(note.sung.round() as i32),
        cents: cents(note.sung),
        plays_at,
        plays_cents: cents(plays_at),
    }
}

impl Tuner for TakeTuner {
    fn request(&self, items: Items, request: TuningRequest) -> Result<Vec<TuningAction>, TunerError> {
        match request {
            TuningRequest::AnalyseTakes { items: ids, again } => self.analyse(&items, &ids, again),
            TuningRequest::RenderTunedTake { id, file } => {
                let (source, tuning) = self.analysed(&items, id)?;
                let unwritten = |why: String| TunerError::Unwritten { file: file.clone(), why };
                recording::free(&file).map_err(unwritten)?;
                let (_, tuned) = self.rendered(&source, &tuning)?;
                tuned.write(&file).map_err(unwritten)?;
                Ok(Vec::new())
            }
        }
    }

    fn answer(&self, items: Items, query: TuningQuery) -> Result<TuningAnswer, TunerError> {
        match query {
            TuningQuery::ListTunedNotes { id } => {
                let (_, tuning) = self.analysed(&items, id)?;
                Ok(TuningAnswer::Notes {
                    scale: best_scale(&tuning.notes),
                    bypass: tuning.bypass,
                    notes: tuning.notes.iter().map(listed).collect(),
                })
            }
            TuningQuery::ProposeTuning { id, snap } => {
                let (_, tuning) = self.analysed(&items, id)?;
                let snap = snap.unwrap_or_else(|| Snap::natural(best_scale(&tuning.notes).unwrap_or(Scale::CHROMATIC)));
                let notes = propose(&tuning.notes, &snap);
                let doubtful = notes.iter().filter(|note| note.doubt.is_some()).map(|note| note.note).collect();
                Ok(TuningAnswer::Proposal { snap, notes, doubtful })
            }
            TuningQuery::MeasureTuning { id } => {
                let (source, tuning) = self.analysed(&items, id)?;
                self.measure(&source, &tuning)
            }
            TuningQuery::GetSungCurve { id } => {
                let source = take_of(&items, id)?.0;
                let heard = self.heard(&source)?;
                let pitch = heard.curve.iter().map(|pitch| if pitch.is_nan() { 0.0 } else { *pitch }).collect();
                Ok(TuningAnswer::Curve(Curve {
                    source: source.0,
                    hop: CURVE_HOP,
                    pitch,
                    loudness: heard.loudness.clone(),
                }))
            }
        }
    }

    fn take(&self, source: MediaId, tuning: Tuning, rate: u32) -> Option<Arc<dyn TunedTake>> {
        let mut state = self.shared.state();
        let place = place(&state.folder, &source);
        if let Some(plan) = state.playing(&place, rate, &tuning) {
            return Some(plan);
        }
        if matches!(state.known.get(&source), Some(Known::Unreadable { tried, .. }) if tried.is_none_or(|tried| tried.elapsed() > RETRY)) {
            state.known.remove(&source);
        }
        if !state.known.contains_key(&source) {
            state = self.shared.ask(&source, state);
        }
        let Some(Known::Heard(heard)) = state.known.get(&source).cloned() else {
            return None;
        };
        drop(state);
        Some(self.plan(&heard, place, tuning, rate))
    }

    fn take_ahead(&self, folder: String, source: MediaId, tuning: Tuning, rate: u32) -> Option<Arc<dyn TunedTake>> {
        let place = place(&folder, &source);
        let playing = self.shared.state().playing(&place, rate, &tuning);
        if let Some(plan) = playing {
            return Some(plan);
        }
        // By its full path where it isn't here itself (its proxy may be):
        // the media store is in another song's folder.
        let named = Kept::of(&folder, &source).map_or(&place, |_| &source);
        let heard = self.shared.hear(named, &folder).ok()?;
        Some(self.plan(&heard, place, tuning, rate))
    }

    fn on_heard(&self, wake: Wake) {
        self.shared.wakes.lock().unwrap_or_else(PoisonError::into_inner).push(wake);
    }

    fn pending(&self) -> usize {
        self.shared.state().waiting.len()
    }

    fn ended(&self) -> u64 {
        self.shared.ended.load(Ordering::Acquire)
    }

    fn wait_heard(&self, most: Duration) -> bool {
        let state = self.shared.state();
        let (state, _) = self
            .shared
            .changed
            .wait_timeout_while(state, most, |state| !state.waiting.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        state.waiting.is_empty()
    }

    fn set_folder(&self, folder: String) {
        let mut state = self.shared.state();
        if state.folder == folder {
            return;
        }
        state.folder = folder;
        state.known.clear();
        // Those known by where they are stay what they are.
        state.plans.retain(|(place, ..)| Path::new(&place.0).is_absolute());
    }
}

impl State {
    /// The plan being played already of the recording at `place`.
    fn playing(&mut self, place: &MediaId, rate: u32, tuning: &Tuning) -> Option<Arc<Plan>> {
        self.plans.retain(|(.., plan)| plan.strong_count() > 0);
        self.plans
            .iter()
            .find(|(of, at, asked, _)| of == place && *at == rate && asked == tuning)
            .and_then(|(.., plan)| plan.upgrade())
    }
}

/// `source` of the song in `folder` by its full path, as a song made ready
/// names it; as it's named where there's no folder to find it in.
fn place(folder: &str, source: &MediaId) -> MediaId {
    let named = Path::new(folder).join(&source.0);
    match named.to_str() {
        Some(path) if named.is_absolute() => path.into(),
        _ => source.clone(),
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Have `source` heard, if it isn't being already. `state` comes back
    /// locked: with the recording known where there's no thread to hear it on.
    fn ask<'a>(self: &'a Arc<Self>, source: &MediaId, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        if state.waiting.contains(source) {
            return state;
        }
        state.waiting.push_back(source.clone());
        if state.working {
            return state;
        }
        state.working = true;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let shared = self.clone();
            if std::thread::Builder::new()
                .name("vocal tuning".into())
                .spawn(move || shared.work())
                .is_ok()
            {
                return state;
            }
        }
        drop(state);
        self.work();
        self.state()
    }

    /// Hear what's waiting until nothing is.
    fn work(&self) {
        loop {
            let mut state = self.state();
            let Some(source) = state.waiting.front().cloned() else {
                state.working = false;
                return;
            };
            let folder = state.folder.clone();
            drop(state);
            let known = match self.hear(&source, &folder) {
                Ok(heard) => Known::Heard(Arc::new(heard)),
                Err(why) => {
                    tracing::warn!(source = source.0, why, "a take couldn't be heard: it plays as recorded");
                    Known::Unreadable {
                        why,
                        tried: (!cfg!(target_arch = "wasm32")).then(Instant::now),
                    }
                }
            };
            let mut state = self.state();
            state.waiting.pop_front();
            if state.folder == folder {
                state.known.insert(source, known);
            }
            drop(state);
            self.ended.fetch_add(1, Ordering::AcqRel);
            self.changed.notify_all();
            let wakes = self.wakes.lock().unwrap_or_else(PoisonError::into_inner).clone();
            wakes.iter().for_each(|wake| wake());
        }
    }

    /// What's in `source`, of the song in `folder`: as kept, or listened to
    /// now and kept.
    #[tracing::instrument(skip(self, folder), err)]
    fn hear(&self, source: &MediaId, folder: &str) -> Result<Heard, String> {
        let kept = Kept::of(folder, source);
        if let Some(heard) = kept.as_ref().and_then(Kept::read) {
            return Ok(heard);
        }
        // The file it's kept for, even if the media store is in the next
        // song's folder already.
        let file = kept.as_ref().and_then(Kept::recording);
        let job = self
            .jobs
            .as_ref()
            .map(|jobs| (jobs, jobs.start(format!("Listening to {}", name(source)), 0, false)));
        let heard = Recording::to_hear(&self.media, file.as_ref().unwrap_or(source))
            .map(|recording| Heard::listen(&recording.voice(), f64::from(recording.rate)));
        if let Some((jobs, id)) = job {
            jobs.finish(id);
        }
        let heard = heard?;
        if let Some(Err(why)) = kept.filter(|_| self.keeps).map(|kept| kept.write(&heard))
            && !self.unkept.swap(true, Ordering::Relaxed)
        {
            tracing::warn!(source = source.0, %why, "what's heard in takes can't be kept: they're heard again next time");
        }
        Ok(heard)
    }
}

/// A recording as a person knows it: its file's name.
fn name(source: &MediaId) -> &str {
    source.0.rsplit(['/', '\\']).next().unwrap_or(&source.0)
}

#[cfg(test)]
mod tests;
