//! Playing a setlist in the engine: [`Performer`], the
//! [`setlist::SetPerformer`] (and the engine's [`SetPlayback`]).
//!
//! Opening a setlist loads its current song's session as the project, in
//! the entry's key and heard as the setlist says. Playing it plays that
//! song through set playback (`set-playback`'s rule); with roll-on on, or
//! the entry going into the next with a segue, the next song is queued at
//! the current one's end, and the hand-over is made on that frame: the
//! engine is told the clock has reached it ([`Performer::advance_to`]),
//! the next song is loaded and played from its start. Rendering offline
//! through [`Performer::render`] stops on that frame exactly, so the
//! hand-over is on the sample. Next, previous and go to load the song
//! now, and play it from its start when the set is playing.
//!
//! What it needs of the engine is [`Engine`], which the assembly gives it.
//! What it decides is the contracts': `setlist::Stage::apply`,
//! `SetState::apply` and `tick`, and two pure rules here, [`key_actions`]
//! (an entry's key applied to the song: `song_key`'s change of the whole
//! song's key, which moves the pitched items and the chart with it) and
//! [`heard_by_reference`] (reference mode: what the engine plays of a song
//! heard by its reference alone).
//!
//! The key is a step in the open song's own history: undoable there, and
//! saved only if someone saves that song. Hearing is the engine's, never a
//! song's: reference mode changes no session ([`Engine::hear`]), and is
//! saved with the setlist (`Details::hear`).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use item::Items;
use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};
use set_playback::{SetAction, SetError, SetPlayback, SetState, SongId as PlayingId};
use setlist::{
    Availability, EntryId, Followed, Hearing, PerformAction, PerformError, Performance, Piece, Resolved, SetPerformer, SetlistStore,
    SetlistStoreRef, Stage, Transition,
};
use song_key::{Key, KeyChange, SongKeyAction};
use track::TrackId;

/// The engine, as playing a setlist needs it. Every method is the
/// engine's own, done now.
pub trait Engine: Send + Sync {
    /// Open the session in `folder` as the project, in place of what's open.
    fn load(&self, folder: &Path) -> Result<(), String>;
    /// The project open.
    fn project(&self) -> ProjectState;
    /// Run project actions as one step of the open project's history.
    fn change(&self, actions: Vec<ProjectAction>) -> Result<(), String>;
    /// Move the transport to `seconds`, playing from there if `play`.
    fn locate(&self, seconds: f64, play: bool) -> Result<(), String>;
    /// Stop the transport, if it's playing.
    fn stop(&self);
    /// Whether the transport plays: anyone may stop it without a word here.
    fn playing(&self) -> bool;
    /// Whether `folder`'s session is the project open: anyone may open
    /// another in its place.
    fn is_open(&self, folder: &Path) -> bool;
    /// Another song of the set is come to: what belonged to the one before
    /// (the loop played round) ends with it. Nothing by default.
    fn leave_song(&self) {}
    /// The engine's sample rate, in Hz.
    fn rate(&self) -> u32;
    /// Make every song of the setlist just opened ready to go to (their
    /// session folders, in order): an engine that can, starts on it and
    /// returns; going to a song then waits on as little as it can. Nothing
    /// by default.
    fn prepare(&self, folders: &[std::path::PathBuf]) {
        let _ = folders;
    }
    /// Hear every song `by` from now (reference mode, or as each session
    /// says): the engine's own setting, changing no song. Songs made ready
    /// are made ready again after. Nothing by default.
    fn hear(&self, by: Hearing) {
        let _ = by;
    }
    /// How the engine hears songs now ([`Engine::hear`]).
    fn hearing(&self) -> Hearing {
        Hearing::Stems
    }
}

/// The actions that put `project` in `key`: none when it's in it already;
/// the whole song's key changed (its items and chart moved with it) when
/// it has a key; when it has none, `own` (the song's key, from its file)
/// set first as its key from the start. None at all when neither says
/// what key the song is in: there's nothing to move from.
pub fn key_actions(project: &ProjectState, own: Option<Key>, key: Key) -> Vec<ProjectAction> {
    let mut actions = Vec::new();
    let from = match project.key.key() {
        Some(from) => from,
        None => match own {
            Some(own) => {
                actions.push(ProjectAction::SongKey(SongKeyAction::SetKeyChange {
                    change: KeyChange { at: 0.0, key: own },
                }));
                own
            }
            None => return Vec::new(),
        },
    };
    if from.root != key.root {
        actions.push(ProjectAction::SongKey(SongKeyAction::ChangeSongKey {
            root: key.root,
            sharps: key.sharps,
        }));
    }
    actions
}

/// Whether a track's own name makes it a guide: the click, count-ins and
/// spoken cues a band plays to (`Guide`, `Click`, `Count-in`, `Cues`, any
/// case), or tagged `+G:GUIDE` or `+G:CLICK`.
fn names_a_guide(name: &str) -> bool {
    let plain: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let upper = name.to_ascii_uppercase();
    [
        "guide",
        "guides",
        "guidetrack",
        "click",
        "clicks",
        "clicktrack",
        "countin",
        "count",
        "cue",
        "cues",
    ]
    .contains(&plain.as_str())
        || upper.contains("+G:GUIDE")
        || upper.contains("+G:CLICK")
}

/// The reference tracks of `project`: each track named or tagged a
/// reference, and every track in one (a `Reference` folder's children).
pub fn reference_tracks(project: &ProjectState) -> BTreeSet<TrackId> {
    song_base::reference_tracks(&project.tracks)
}

/// The guide tracks of `project`, as [`reference_tracks`]: each named or
/// tagged a guide, and every track in a guide folder.
pub fn guide_tracks(project: &ProjectState) -> BTreeSet<TrackId> {
    song_base::tracks_named(&project.tracks, names_a_guide)
}

/// What the engine plays of `project` in reference mode: only the
/// reference tracks' sound, heard even where the session mutes them (the
/// tracks and the folders they're in unmuted), every item of a kind that
/// `sounds` (audio, MIDI) on any other track left out, so it's never
/// loaded or streamed. Everything else (lighting, video, the chart,
/// markers, the buses a reference is sent through) is the session's.
/// `None` when no reference track has anything that sounds: the song is
/// heard as its session says. With `guide`, its guide tracks are heard
/// too. Never a step in the song's history.
pub fn heard_by_reference(project: &ProjectState, sounds: impl Fn(&str) -> bool, guide: bool) -> Option<ProjectState> {
    let reference = reference_tracks(project);
    let all = project.items.all();
    if !all.iter().any(|item| reference.contains(&item.track) && sounds(&item.kind)) {
        return None;
    }
    let mut kept = reference;
    if guide {
        kept.extend(guide_tracks(project));
    }
    let mut heard = project.clone();
    heard.items = Items::from_items(all.iter().filter(|item| kept.contains(&item.track) || !sounds(&item.kind)).cloned());
    // Each track kept, and the folders it's in, heard.
    let mut unmute: BTreeSet<TrackId> = BTreeSet::new();
    for id in &kept {
        let mut at = Some(*id);
        while let Some(one) = at.filter(|one| unmute.insert(*one)) {
            at = project.tracks.get(one).and_then(|track| track.parent);
        }
    }
    for id in unmute {
        if heard.mixer.strip(id).muted {
            let action = ProjectAction::Mixer(MixerAction::SetMute {
                id: StripId::Track(id),
                muted: false,
            });
            // A track that's there can always be unmuted.
            if let Ok(unmuted) = heard.apply(&action) {
                heard = unmuted;
            }
        }
    }
    Some(heard)
}

/// What the engine plays of `project` in reference mode, a playback
/// session: [`heard_by_reference`] (the song as its session says when it
/// has no reference), with no effect at all on any track, input, item or
/// the master, so no plug-in is ever made. Only the engine's copy: the
/// saved chains are the session's, back as they were when reference mode
/// is off.
pub fn reference_playback(project: &ProjectState, sounds: impl Fn(&str) -> bool, guide: bool) -> ProjectState {
    let mut heard = heard_by_reference(project, sounds, guide).unwrap_or_else(|| project.clone());
    heard.effects = Default::default();
    heard
}

struct Inner {
    /// The session folder loaded, when this performer loaded it: a song
    /// of the same session (a part of one show) is gone to without loading
    /// it again.
    loaded: Option<String>,
    /// Each song (its folder) an entry of the set moved to another key: the
    /// key it had, and the one it was moved to. The song keeps the move, so
    /// an entry with no key of its own plays it in the one it had again.
    moved: BTreeMap<String, (Key, Key)>,
    /// The entries next (or previous) came to that wouldn't open, since the
    /// last song that did: the one after is gone to instead.
    refused: Vec<EntryId>,
    stage: Stage,
    /// The setlist open, its songs looked for.
    resolved: Option<Resolved>,
    /// What set playback is doing, by entry: [`PlayingId`] is the entry's id.
    set: SetState,
    /// The engine's clock, in frames, as last told.
    now: u64,
}

/// Where a song starts and ends in its session, seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    start: f64,
    end: f64,
}

/// A setlist played in the engine.
pub struct Performer<E: Engine> {
    engine: E,
    store: SetlistStoreRef,
    inner: Mutex<Inner>,
    /// The performance as the last change left it, copied out as each
    /// change lets go of `inner` ([`Held`]): what [`SetPerformer::performance`]
    /// reads. `inner` is held through a whole song switch (reading the
    /// setlist's files, opening the session), and a window asks every frame.
    published: Mutex<Option<Performance>>,
    /// The loaded song's end and when it was read: [`rolls_into`] is asked
    /// every few milliseconds while playing, and reading the end reads the
    /// whole project, so it's read again only after [`END_KEPT`].
    end: Mutex<Option<(std::time::Instant, f64)>>,
}

/// How long the loaded song's end is kept before it's read again.
const END_KEPT: std::time::Duration = std::time::Duration::from_millis(500);

/// [`Performer`]'s `inner`, held: as it's let go, the performance it
/// leaves is copied to `published`, where it's read without waiting for
/// whatever holds `inner` next.
struct Held<'a> {
    inner: MutexGuard<'a, Inner>,
    published: &'a Mutex<Option<Performance>>,
}

impl core::ops::Deref for Held<'_> {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.inner
    }
}

impl core::ops::DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.inner
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let now = &self.inner.stage.performance;
        let mut published = self.published.lock().unwrap_or_else(PoisonError::into_inner);
        if published.as_ref() != now.as_ref() {
            published.clone_from(now);
        }
    }
}

fn stage_error(folder: &str) -> impl Fn(String) -> PerformError + '_ {
    move |why| PerformError::Stage {
        folder: folder.into(),
        why,
    }
}

fn set_refused(why: SetError) -> PerformError {
    PerformError::Stage {
        folder: String::new(),
        why: why.to_string(),
    }
}

impl<E: Engine> Performer<E> {
    pub fn new(engine: E, store: SetlistStoreRef) -> Performer<E> {
        Performer {
            engine,
            store,
            end: Mutex::new(None),
            published: Mutex::new(None),
            inner: Mutex::new(Inner {
                loaded: None,
                moved: BTreeMap::new(),
                refused: Vec::new(),
                stage: Stage::default(),
                resolved: None,
                set: SetState::default(),
                now: 0,
            }),
        }
    }

    pub fn engine(&self) -> &E {
        &self.engine
    }

    /// Nothing that holds it panics halfway through a change. Let go, the
    /// performance it leaves is published ([`Held`]).
    fn lock(&self) -> Held<'_> {
        Held {
            inner: self.inner.lock().unwrap_or_else(PoisonError::into_inner),
            published: &self.published,
        }
    }

    /// Load `entry`'s song as the project (unless its session is the one
    /// loaded: a part of the same show), in its key (heard as the engine
    /// hears every song). Gives where the song starts and ends, seconds: its
    /// part's, else 0 and its session's end.
    fn enter(&self, inner: &mut Inner, entry: EntryId) -> Result<Span, PerformError> {
        let resolved = inner.resolved.as_ref().ok_or(PerformError::NothingOpen)?;
        let (entry, availability) = resolved.find(entry).ok_or(PerformError::NoSuchEntry { entry })?;
        let Availability::Here { folder, key: own, .. } = availability else {
            return Err(PerformError::NoSuchEntry { entry: entry.id });
        };
        let part = match &entry.piece {
            Piece::Song { part, .. } => *part,
            _ => None,
        };
        let (folder, own) = (folder.clone(), *own);
        let entry = entry.clone();
        let load = inner.loaded.as_deref() != Some(folder.as_str()) || !self.engine.is_open(Path::new(&folder));
        if load {
            self.engine.load(Path::new(&folder)).map_err(stage_error(&folder))?;
            inner.loaded = Some(folder.clone());
        }
        if load || inner.stage.performance.as_ref().is_some_and(|was| was.current != entry.id) {
            self.engine.leave_song();
        }
        let folder = &folder;
        let project = self.engine.project();
        let is = project.key.key();
        // Moved to another key since by a person: that's its key now.
        let from = inner
            .moved
            .remove(folder)
            .filter(|(_, to)| is.is_some_and(|is| is.root == to.root))
            .map(|(from, _)| from);
        let mut actions = Vec::new();
        match (&entry.piece, from) {
            (Piece::Song { key: Some(key), .. }, from) => {
                actions.extend(key_actions(&project, own, *key));
                if let Some(from) = from.or(is).or(own).filter(|from| from.root != key.root) {
                    inner.moved.insert(folder.clone(), (from, *key));
                }
            }
            (Piece::Song { key: None, .. }, Some(from)) => actions.extend(key_actions(&project, own, from)),
            _ => {}
        }
        if !actions.is_empty() {
            self.engine.change(actions).map_err(stage_error(folder))?;
        }
        Ok(match part {
            Some(part) => Span {
                start: part.start,
                end: part.end,
            },
            None => Span {
                start: 0.0,
                end: self.song_end(true),
            },
        })
    }

    /// The loaded song's end: read now if `fresh` (or not read lately),
    /// else as kept.
    fn song_end(&self, fresh: bool) -> f64 {
        let mut kept = self.end.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !fresh
            && let Some((at, end)) = *kept
            && at.elapsed() < END_KEPT
        {
            return end;
        }
        let end = self.engine.project().end();
        *kept = Some((std::time::Instant::now(), end));
        end
    }

    /// Where the song now loaded starts and ends, without loading it.
    fn span_of(&self, inner: &Inner, entry: EntryId) -> Span {
        let part = inner
            .resolved
            .as_ref()
            .and_then(|resolved| resolved.find(entry))
            .and_then(|(entry, _)| match &entry.piece {
                Piece::Song { part, .. } => *part,
                _ => None,
            });
        match part {
            Some(part) => Span {
                start: part.start,
                end: part.end,
            },
            None => Span {
                start: 0.0,
                end: self.song_end(false),
            },
        }
    }

    /// Whether `entry` rolls on into the next: roll-on, or its segue.
    fn rolls_on(inner: &Inner, performance: &Performance, entry: EntryId) -> bool {
        let segue = inner
            .resolved
            .as_ref()
            .and_then(|resolved| resolved.find(entry))
            .is_some_and(|(entry, _)| entry.transition == Transition::Segue);
        performance.live || segue
    }

    /// With the set playing `entry` (ending at `end`), queue the next song
    /// at its end if it rolls on; call off anything queued if it doesn't.
    fn queue_after(&self, inner: &mut Inner, performance: &Performance, end: f64) -> Result<(), PerformError> {
        let rate = self.engine.rate();
        if inner.set.queued.is_some_and(|queued| queued.frame.is_none()) {
            inner.set = inner.set.apply(&SetAction::Unqueue, inner.now, rate).map_err(set_refused)?;
        }
        let (Some(next), true) = (performance.next(), Self::rolls_on(inner, performance, performance.current)) else {
            return Ok(());
        };
        if end <= 0.0 || inner.set.playing.is_none() || inner.set.queued.is_some() {
            return Ok(());
        }
        inner.set = inner
            .set
            .apply(
                &SetAction::QueueSong {
                    song: PlayingId(next.0),
                    at: end,
                },
                inner.now,
                rate,
            )
            .map_err(set_refused)?;
        Ok(())
    }

    /// Play `entry`, already loaded, from its start, now.
    fn play_from_start(&self, inner: &mut Inner, performance: &Performance, span: Span) -> Result<(), PerformError> {
        let rate = self.engine.rate();
        if inner.set.playing.is_some() {
            inner.set = inner.set.apply(&SetAction::StopSong, inner.now, rate).map_err(set_refused)?;
        }
        inner.set = inner
            .set
            .apply(
                &SetAction::PlaySong {
                    song: PlayingId(performance.current.0),
                    from: span.start,
                },
                inner.now,
                rate,
            )
            .map_err(set_refused)?;
        self.engine.locate(span.start, true).map_err(stage_error(""))?;
        self.queue_after(inner, performance, span.end)
    }

    /// The engine's clock has reached `now`: a hand-over that's come is
    /// made, the next song loaded and playing from its start (and the one
    /// after it queued, if it rolls on).
    pub fn advance_to(&self, now: u64) -> Result<(), PerformError> {
        let mut inner = self.lock();
        inner.now = now;
        let before = inner.set.playing.map(|playing| playing.song);
        inner.set = inner.set.tick(now, self.engine.rate());
        let after = inner.set.playing.map(|playing| playing.song);
        let (Some(after), true) = (after, before != after) else {
            return Ok(());
        };
        let Some(performance) = inner.stage.performance.clone() else {
            // No setlist open: the next song is the project open, from its start.
            return self.engine.locate(0.0, true).map_err(stage_error(""));
        };
        let performance = Performance {
            current: EntryId(after.0),
            ..performance
        };
        let span = self.enter(&mut inner, performance.current)?;
        self.engine.locate(span.start, true).map_err(stage_error(""))?;
        inner.stage.performance = Some(performance.clone());
        self.queue_after(&mut inner, &performance, span.end)
    }

    /// Where the current song ends in its session (seconds), when the set
    /// rolls on from it: what a real-time engine goes to the next song at
    /// ([`PerformAction::NextSong`], which finds it in the setlist as it is
    /// by then, or says this was the last).
    pub fn rolls_on_at(&self) -> Option<f64> {
        let inner = self.lock();
        let performance = inner.stage.performance.as_ref()?;
        Self::rolls_on(&inner, performance, performance.current).then(|| self.span_of(&inner, performance.current).end)
    }

    /// The folder of the song after the current one, when it's here: in the
    /// setlist as it is now, as next finds it (a song added since it was
    /// opened too).
    pub fn next_folder(&self) -> Option<std::path::PathBuf> {
        let performance = self.lock().stage.performance.clone()?;
        let resolved = self.store.resolve(performance.setlist.clone()).ok()?;
        let next = performance.follow(&resolved)?.next()?;
        match resolved.find(next)?.1 {
            Availability::Here { folder, .. } => Some(std::path::PathBuf::from(folder)),
            _ => None,
        }
    }

    /// The open setlist was edited: the song loaded goes to the key its
    /// entry names now, so Play plays it. Not while it plays (the band's
    /// tracks would jump a key): then it's as it was until gone to again.
    pub fn take_edits(&self) -> Result<(), PerformError> {
        let mut inner = self.lock();
        let Some(performance) = inner.stage.performance.clone() else {
            return Ok(());
        };
        if self.engine.playing() {
            return Ok(());
        }
        let resolved = self.store.resolve(performance.setlist.clone())?;
        let named = |resolved: &Resolved| match resolved.find(performance.current) {
            Some((
                setlist::Entry {
                    piece: Piece::Song { key, .. },
                    ..
                },
                Availability::Here { folder, .. },
            )) => Some((folder.clone(), *key)),
            _ => None,
        };
        let (Some(now), was) = (named(&resolved), inner.resolved.as_ref().and_then(named)) else {
            return Ok(());
        };
        // Another song opened by hand since stays open.
        if was.as_ref() == Some(&now) || inner.loaded.as_deref() != Some(now.0.as_str()) || !self.engine.is_open(Path::new(&now.0)) {
            return Ok(());
        }
        inner.resolved = Some(resolved);
        self.enter(&mut inner, performance.current).map(drop)
    }

    /// The song `action` goes to from `stage`: next and previous go past
    /// the ones that wouldn't open, once.
    fn step(inner: &mut Inner, stage: Stage, action: &PerformAction, resolved: Option<&Resolved>) -> Result<Stage, PerformError> {
        let mut next = stage.apply(action, resolved)?;
        // An entry is numbered within its set: another set's say nothing.
        if matches!(action, PerformAction::OpenSetlist { .. } | PerformAction::CloseSetlist) {
            inner.refused.clear();
        }
        if matches!(action, PerformAction::NextSong | PerformAction::PreviousSong) {
            while next.performance.as_ref().is_some_and(|at| inner.refused.contains(&at.current)) {
                next = next.apply(action, resolved).inspect_err(|_| inner.refused.clear())?;
            }
        }
        Ok(next)
    }

    /// Go to `entry`, kept as one that wouldn't open when it doesn't.
    fn go(&self, inner: &mut Inner, entry: EntryId) -> Result<Span, PerformError> {
        let gone = self.enter(inner, entry);
        match &gone {
            Ok(_) => inner.refused.clear(),
            Err(_) => inner.refused.push(entry),
        }
        gone
    }

    /// The next frame something happens on (a queued hand-over), if any.
    pub fn next_boundary(&self) -> Option<u64> {
        let inner = self.lock();
        let (playing, queued) = (inner.set.playing?, inner.set.queued?);
        Some(queued.frame.unwrap_or_else(|| playing.frame_of(queued.at, self.engine.rate())))
    }

    /// Render `frames` frames from `now` with `render` (frames at a
    /// time), stopping on every hand-over's frame to make it: the next
    /// song starts on exactly that sample.
    pub fn render<R>(&self, now: u64, frames: u64, mut render: impl FnMut(u64) -> Result<(), R>) -> Result<(), RenderError<R>> {
        let end = now + frames;
        let mut at = now;
        self.advance_to(at).map_err(RenderError::Perform)?;
        while at < end {
            let until = self.next_boundary().filter(|frame| *frame > at && *frame < end).unwrap_or(end);
            render(until - at).map_err(RenderError::Render)?;
            at = until;
            self.advance_to(at).map_err(RenderError::Perform)?;
        }
        Ok(())
    }

    /// The session folders of the setlist open that are here, in order.
    fn folders(inner: &Inner) -> Vec<std::path::PathBuf> {
        inner
            .resolved
            .iter()
            .flat_map(|resolved| &resolved.availability)
            .filter_map(|found| match found {
                Availability::Here { folder, .. } => Some(std::path::PathBuf::from(folder)),
                _ => None,
            })
            .collect()
    }

    fn followed_in(inner: &Inner) -> Option<Followed> {
        let performance = inner.stage.performance.as_ref()?;
        let resolved = inner.resolved.as_ref()?;
        let (entry, availability) = resolved.find(performance.current)?;
        let (
            Piece::Song {
                song, title, key, plan, ..
            },
            Availability::Here {
                folder, chart, key: own, ..
            },
        ) = (&entry.piece, availability)
        else {
            return None;
        };
        Some(Followed {
            setlist: performance.setlist.clone(),
            entry: entry.id,
            song: song.clone(),
            title: title.clone(),
            folder: folder.clone(),
            chart: chart.clone(),
            key: key.or(*own),
            plan: plan.clone(),
        })
    }
}

/// Why a render through [`Performer::render`] stopped.
#[derive(Debug, thiserror::Error)]
pub enum RenderError<R> {
    #[error("rendering: {0}")]
    Render(R),
    #[error("the hand-over: {0}")]
    Perform(PerformError),
}

impl<E: Engine> SetPerformer for Performer<E> {
    fn perform(&self, action: PerformAction) -> Result<(), PerformError> {
        let mut inner = self.lock();
        let rate = self.engine.rate();
        let resolved = match &action {
            PerformAction::OpenSetlist { setlist, .. } => Some(self.store.resolve(setlist.clone())?),
            // Looked for again: a song folder may have arrived or gone.
            PerformAction::GoToSong { .. } | PerformAction::NextSong | PerformAction::PreviousSong => inner
                .stage
                .performance
                .as_ref()
                .map(|performance| self.store.resolve(performance.setlist.clone()))
                .transpose()?,
            PerformAction::CloseSetlist
            | PerformAction::PlaySetlist
            | PerformAction::StopSetlist
            | PerformAction::SetLive { .. }
            | PerformAction::Hear { .. } => None,
        };
        // Stopped at the transport, the set isn't playing either.
        if inner.set.playing.is_some() && !self.engine.playing() {
            inner.set = inner.set.apply(&SetAction::StopSong, inner.now, rate).map_err(set_refused)?;
        }
        let was = inner.stage.performance.clone();
        // A changed setlist (or songs come and gone) keeps its place.
        let stage = match (&resolved, &inner.stage.performance, &action) {
            (Some(resolved), Some(performance), PerformAction::GoToSong { .. } | PerformAction::NextSong | PerformAction::PreviousSong) => {
                Stage {
                    performance: Some(performance.follow(resolved).ok_or_else(|| PerformError::NothingToPlay {
                        setlist: performance.setlist.clone(),
                    })?),
                }
            }
            _ => inner.stage.clone(),
        };
        // The song playing gone from the setlist, its place is the song that
        // came after it: next is that one, not the one after it.
        let action = match (&action, &was, &stage.performance) {
            (PerformAction::NextSong, Some(was), Some(now)) if was.current != now.current && !was.comes_before(now.current) => {
                PerformAction::GoToSong { entry: now.current }
            }
            _ => action,
        };
        let mut next = Self::step(&mut inner, stage, &action, resolved.as_ref())?;
        let held = match resolved {
            Some(_) => std::mem::replace(&mut inner.resolved, resolved),
            None => None,
        };
        // Reference mode is the engine's: a setlist opened while it's on
        // (the launch flag, or another setlist) is heard in it too.
        if let (PerformAction::OpenSetlist { .. }, Some(performance)) = (&action, next.performance.as_mut()) {
            if self.engine.hearing().is_reference() {
                performance.hearing = self.engine.hearing();
            }
            self.engine.hear(performance.hearing);
        }
        let playing = inner.set.playing.is_some();
        match (&action, next.performance.clone()) {
            (PerformAction::CloseSetlist, _) | (_, None) => {
                if playing {
                    inner.set = inner.set.apply(&SetAction::StopSong, inner.now, rate).map_err(set_refused)?;
                }
                self.engine.stop();
                inner.resolved = None;
            }
            (PerformAction::OpenSetlist { .. }, Some(performance)) => {
                if playing {
                    inner.set = inner.set.apply(&SetAction::StopSong, inner.now, rate).map_err(set_refused)?;
                    self.engine.stop();
                }
                let span = match self.enter(&mut inner, performance.current) {
                    Ok(span) => span,
                    Err(why) => {
                        // Still in the setlist open before: its songs, not this one's.
                        inner.resolved = held;
                        return Err(why);
                    }
                };
                self.engine.locate(span.start, false).map_err(stage_error(""))?;
                // Every song of it made ready, the open one first loaded.
                self.engine.prepare(&Self::folders(&inner));
            }
            (PerformAction::NextSong | PerformAction::PreviousSong | PerformAction::GoToSong { .. }, Some(performance)) => {
                let span = self.go(&mut inner, performance.current)?;
                if playing {
                    self.play_from_start(&mut inner, &performance, span)?;
                } else {
                    self.engine.locate(span.start, false).map_err(stage_error(""))?;
                }
            }
            (PerformAction::PlaySetlist, Some(performance)) => {
                if !playing {
                    let span = self.span_of(&inner, performance.current);
                    self.play_from_start(&mut inner, &performance, span)?;
                }
            }
            (PerformAction::StopSetlist, Some(_)) => {
                if playing {
                    inner.set = inner.set.apply(&SetAction::StopSong, inner.now, rate).map_err(set_refused)?;
                }
                self.engine.stop();
            }
            (PerformAction::SetLive { .. }, Some(performance)) => {
                if playing {
                    let end = self.span_of(&inner, performance.current).end;
                    self.queue_after(&mut inner, &performance, end)?;
                }
            }
            (PerformAction::Hear { by }, Some(performance)) => {
                if self.engine.hearing() != *by {
                    self.engine.hear(*by);
                    // Every song made ready again, as it's now heard.
                    self.engine.prepare(&Self::folders(&inner));
                }
                // Saved with the setlist (this alone: its other details may have
                // changed since it was opened), so it opens this way. A setlist
                // that can't be written (a read-only folder) still hears
                // it now; the store says why among its problems.
                let saved = inner
                    .resolved
                    .as_ref()
                    .map(|resolved| &resolved.setlist)
                    .filter(|setlist| setlist.details.hear != *by);
                if let Some(setlist) = saved {
                    let details = setlist::Details {
                        hear: *by,
                        ..setlist.details.clone()
                    };
                    if self
                        .store
                        .execute(setlist::SetlistAction::ChangeDetails {
                            setlist: performance.setlist.clone(),
                            from: setlist.details.clone(),
                            to: details.clone(),
                        })
                        .is_ok()
                        && let Some(resolved) = inner.resolved.as_mut()
                    {
                        resolved.setlist.details = details;
                    }
                }
            }
        }
        inner.stage = next;
        Ok(())
    }

    fn performance(&self) -> Option<Performance> {
        self.published.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn followed(&self) -> Option<Followed> {
        Self::followed_in(&self.lock())
    }
}

/// Set playback by its rule, on the clock [`Performer::advance_to`] is
/// told, done in the engine: playing a song of the setlist open loads it
/// (in its key, heard as the performance says) and plays it from `from`;
/// with no setlist open the song is the project open. Stopping stops the
/// transport. Queueing and unqueueing are the rule's alone until the
/// hand-over is made (`advance_to`).
impl<E: Engine> SetPlayback for Performer<E> {
    fn execute(&self, action: SetAction) -> Result<(), SetError> {
        let mut inner = self.lock();
        let next = inner.set.apply(&action, inner.now, self.engine.rate())?;
        match action {
            SetAction::PlaySong { song, from } => {
                // A part of a show starts where its part does: `from` before it is its start.
                let mut at = from;
                if let Some(performance) = inner.stage.performance.clone() {
                    let performance = Performance {
                        current: EntryId(song.0),
                        ..performance
                    };
                    let span = self
                        .enter(&mut inner, performance.current)
                        .map_err(|_| SetError::NotHere { song })?;
                    at = at.max(span.start);
                    inner.stage.performance = Some(performance);
                }
                self.engine.locate(at, true).map_err(|_| SetError::NotHere { song })?;
            }
            SetAction::StopSong => self.engine.stop(),
            SetAction::QueueSong { .. } | SetAction::Unqueue => {}
        }
        inner.set = next;
        Ok(())
    }

    fn state(&self) -> SetState {
        self.lock().set
    }

    fn now(&self) -> u64 {
        self.lock().now
    }
}

#[cfg(test)]
mod tests;
