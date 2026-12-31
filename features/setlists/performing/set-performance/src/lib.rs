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
//! Every song of the setlist is made ready ahead while they fit a budget
//! of memory; past it, the one the set stands on and the two after it
//! (`set_playback::held`). The performer says where the set stands and
//! which songs are asked for or let go by name; the engine, which knows what
//! each takes, holds them ([`Engine::stands_at`], [`Engine::holding`]).
//!
//! What it needs of the engine is [`Engine`], which the assembly gives it.
//! What it decides is the contracts': `setlist::Stage::apply`,
//! `SetState::apply` and `tick`. What an entry's key does to its song, and
//! what the engine plays of a song heard by its reference alone (reference
//! mode), are `reference-playback`'s, the same for every app.
//!
//! The key is a step in the open song's own history: undoable there, and
//! saved only if someone saves that song. Hearing is the engine's, never a
//! song's: reference mode changes no session ([`Engine::hear`]), and is
//! saved with the setlist (`Details::hear`).

pub mod called;
mod live;
mod moves;
mod within;

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use project::{ProjectAction, ProjectState};
use reference_playback::key_actions;
use set_playback::{Prepared, PreparedSong, SetAction, SetError, SetPlayback, SetPrepared, SetState, SongId as PlayingId};
use setlist::{
    Availability, EntryId, Followed, Hearing, PerformAction, PerformError, Performance, Piece, Resolved, SetPerformer, SetlistStore,
    SetlistStoreRef, Stage, Transition,
};
use song_key::Key;
pub use within::Kept;
use within::Moving;

/// The engine, as playing a setlist needs it. Every method is the
/// engine's own, done now.
pub trait Engine: Send + Sync {
    /// Open the session in `folder` as the project, in place of what's open.
    fn load(&self, folder: &Path) -> Result<(), String>;
    /// Whether the session in `folder` is still the one open: another may
    /// have been opened since it was loaded, by hand or by an agent.
    /// `true` for an engine nothing else opens songs in.
    fn is_open(&self, folder: &Path) -> bool {
        let _ = folder;
        true
    }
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
    /// Another song of the set is come to: what belonged to the one before
    /// (the loop played round) ends with it. Nothing by default.
    fn leave_song(&self) {}
    /// Songs the setlist open has now that it hadn't, made ready beside the
    /// others. Nothing by default.
    fn prepare_more(&self, folders: &[std::path::PathBuf]) {
        let _ = folders;
    }
    /// The engine's sample rate, in Hz.
    fn rate(&self) -> u32;
    /// Make every song of the setlist just opened ready to go to (their
    /// session folders, in order): an engine that can, starts on it and
    /// returns; going to a song then waits on as little as it can. Nothing
    /// by default.
    fn prepare(&self, folders: &[std::path::PathBuf]) {
        let _ = folders;
    }
    /// The set stands on the first of `coming`, and goes on through the
    /// others (their session folders): what a set too big for its budget is
    /// held by. Nothing by default.
    fn stands_at(&self, coming: &[std::path::PathBuf]) {
        let _ = coming;
    }
    /// Hold the song in `folder` ready, wherever the set stands.
    ///
    /// # Errors
    ///
    /// The budget hasn't the room.
    fn prepare_song(&self, folder: &Path) -> Result<(), NoRoom> {
        let _ = folder;
        Ok(())
    }
    /// Let go of the song in `folder`, made ready, until it's asked for or
    /// gone to. Nothing by default.
    fn release_song(&self, folder: &Path) {
        let _ = folder;
    }
    /// The most memory the songs held may take, bytes; none is the engine's
    /// own choice. Nothing by default.
    fn set_memory_budget(&self, bytes: Option<u64>) {
        let _ = bytes;
    }
    /// What it holds of the set, and in what budget. Nothing by default.
    fn holding(&self) -> Holding {
        Holding::default()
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
    /// Where it plays, as its clock has it now: `None` for an engine that
    /// doesn't say, which makes no moves within a song.
    fn playhead(&self) -> Option<Playhead> {
        None
    }
    /// Play from one second to another round and round; none: on past it.
    ///
    /// # Errors
    ///
    /// Its words, when it can't.
    fn go_round(&self, stretch: Option<(f64, f64)>) -> Result<(), String> {
        let _ = stretch;
        Err("this engine plays nothing round".into())
    }
    /// While playing, be at `seconds` on frame `at` of the engine's clock.
    ///
    /// # Errors
    ///
    /// Its words, when it can't.
    fn locate_at(&self, seconds: f64, at: u64) -> Result<(), String> {
        let _ = (seconds, at);
        Err("this engine makes no moves on a frame".into())
    }
    /// Stop on frame `at` of the engine's clock, faded out over the `fade`
    /// frames before it.
    ///
    /// # Errors
    ///
    /// Its words, when it can't.
    fn stop_at(&self, at: u64, fade: u64) -> Result<(), String> {
        let _ = (at, fade);
        Err("this engine makes no moves on a frame".into())
    }
    /// Take back a [`locate_at`](Self::locate_at) or a
    /// [`stop_at`](Self::stop_at) that isn't made yet.
    fn call_off(&self) {}
    /// Click from one second of the song up to another, with the metronome
    /// off too: bars counted in. Nothing by default.
    fn count(&self, span: Option<(f64, f64)>) {
        let _ = span;
    }
    /// Mute and trim the open song's stems so, over its own mix, which
    /// stays as it is; any other is as the song has it. Nothing by default.
    fn mix_stems(&self, stems: &[setlist::StemMix]) {
        let _ = stems;
    }
    /// Timecode sent from here says `start` where the open song starts; none:
    /// the song's own time. `comes`: from where the song coming in lands on,
    /// what plays till then keeping its own. Nothing by default.
    fn play_timecode(&self, start: Option<setlist::SongTimecode>, comes: bool) {
        let _ = (start, comes);
    }

    /// Put the open song's hardware synths on these patches, in place of
    /// the song's own on the same track and channel. Nothing by default.
    fn play_patches(&self, patches: &[setlist::PatchOverride]) {
        let _ = patches;
    }
    /// The pad in `file` may be asked for soon. Nothing by default.
    fn prepare_pad(&self, file: &Path) {
        let _ = file;
    }
    /// Play the pad in `file` round and round, whatever song is open, from
    /// frame `at` of the engine's clock (or now), risen over `fade` frames.
    ///
    /// # Errors
    ///
    /// Its words, when it can't.
    fn play_pad(&self, file: &Path, at: u64, fade: u64) -> Result<(), String> {
        let _ = (file, at, fade);
        Err("this engine plays no pads".into())
    }
    /// Fade the pad out over `fade` frames from frame `at` (or now).
    fn stop_pad(&self, at: u64, fade: u64) {
        let _ = (at, fade);
    }
    /// How loud the pad is, dB.
    fn pad_level(&self, db: f64) {
        let _ = db;
    }
    /// Play `rate` times as fast, the pitch kept, from frame `at` of the
    /// engine's clock (or now; while it goes to another song, from that
    /// song's first frame).
    ///
    /// # Errors
    ///
    /// Its words, when it can't.
    fn set_speed(&self, rate: f64, at: u64) -> Result<(), String> {
        let _ = (rate, at);
        Err("this engine keeps no pitch at another speed".into())
    }
}

/// Where the engine plays ([`Engine::playhead`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Playhead {
    /// The engine's clock, frames.
    pub clock: u64,
    /// Where in the song that is, seconds.
    pub seconds: f64,
    /// How fast it's played: 1 is normal.
    pub rate: f64,
    /// The stretch played round and round, seconds.
    pub round: Option<(f64, f64)>,
    /// A move it was told of isn't made yet.
    pub moving: bool,
    /// How soon a move told now can be made, frames.
    pub margin: u64,
}

/// A song asked for that the budget hasn't the room for: what the songs
/// held would come to, bytes, and the most they may.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoRoom {
    pub needs: u64,
    pub has: u64,
}

/// What the engine holds of the set ([`Engine::holding`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Holding {
    /// The most memory the songs held may take, and what they do, bytes.
    pub budget: u64,
    pub used: u64,
    pub songs: Vec<HeldSong>,
}

/// One song's session, and how ready it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldSong {
    pub folder: std::path::PathBuf,
    /// The memory it takes held, bytes, once worked out.
    pub bytes: Option<u64>,
    pub prepared: Prepared,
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
    /// The setlist names another key for the song open than it's in, said
    /// while it played: taken once it stops.
    edited: bool,
    /// So it was as its entry went, and is again if the entry comes back.
    was_edited: bool,
    /// The songs made ready since the setlist was opened, for edits of it.
    readied: Vec<std::path::PathBuf>,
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
    /// The move queued in the song, as the engine has it.
    moving: Moving,
    /// The pad and the nudge, as the engine has them.
    live: live::Live,
}

fn plan_of(entry: &setlist::Entry) -> Option<&setlist::SongPlan> {
    match &entry.piece {
        Piece::Song { plan, .. } => Some(plan),
        _ => None,
    }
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
                edited: false,
                was_edited: false,
                readied: Vec::new(),
                refused: Vec::new(),
                stage: Stage::default(),
                resolved: None,
                set: SetState::default(),
                now: 0,
                moving: Moving::default(),
                live: live::Live::default(),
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
        inner.edited = false;
        inner.was_edited = false;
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
        self.engine.mix_stems(plan_of(&entry).map_or(&[], |plan| &plan.stems));
        self.engine.play_patches(plan_of(&entry).map_or(&[], |plan| &plan.patches));
        self.engine.play_timecode(plan_of(&entry).and_then(|plan| plan.timecode), true);
        self.stands_at(inner, entry.id);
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
        let from = self.plays_from(inner, performance.current, span.start);
        inner.set = inner
            .set
            .apply(
                &SetAction::PlaySong {
                    song: PlayingId(performance.current.0),
                    from,
                },
                inner.now,
                rate,
            )
            .map_err(set_refused)?;
        self.engine.locate(from, true).map_err(stage_error(""))?;
        self.queue_after(inner, performance, span.end)
    }

    /// The engine's clock has reached `now`: a hand-over that's come is
    /// made, the next song loaded and playing from its start (and the one
    /// after it queued, if it rolls on).
    pub fn advance_to(&self, now: u64) -> Result<(), PerformError> {
        let mut inner = self.lock();
        inner.now = now;
        self.keep(&mut inner)?;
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
        let mut performance = Performance {
            current: EntryId(after.0),
            ..performance
        };
        let span = self.enter(&mut inner, performance.current)?;
        self.drop_moves(&mut inner, &mut performance);
        let from = self.plays_from(&mut inner, performance.current, span.start);
        inner.set.playing = inner.set.playing.map(|playing| set_playback::Playing { from, ..playing });
        self.engine.locate(from, true).map_err(stage_error(""))?;
        self.arrive(&mut inner, &mut performance);
        inner.stage.performance = Some(performance.clone());
        self.queue_after(&mut inner, &performance, span.end)?;
        self.keep_live(&mut inner)
    }

    /// Where the current song ends in its session (seconds), when the set
    /// rolls on from it: what a real-time engine goes to the next song at
    /// ([`PerformAction::NextSong`], which finds it in the setlist as it is
    /// by then, or says this was the last). Nowhere while a move is to come
    /// within the song; where its last section, left out, begins.
    pub fn rolls_on_at(&self) -> Option<f64> {
        let inner = self.lock();
        let performance = inner.stage.performance.as_ref()?;
        if performance.queued.is_some() {
            let ends = self.ends_at(&inner, performance)?;
            return self.engine.playhead().is_none_or(|head| head.seconds <= ends).then_some(ends);
        }
        Self::rolls_on(&inner, performance, performance.current).then(|| self.span_of(&inner, performance.current).end)
    }

    /// What the setlist open is called.
    pub fn set_name(&self) -> Option<String> {
        self.lock().resolved.as_ref().map(|resolved| resolved.setlist.name.clone())
    }

    /// The folder of the song after the current one, when it's here: in the
    /// setlist as it is now, as next finds it (a song added since it was
    /// opened too).
    pub fn next_folder(&self) -> Option<std::path::PathBuf> {
        self.coming().map(|(folder, _)| folder)
    }

    /// Whether the song after the current one is the session open, in
    /// another key: gone to, what still plays of this one changes key too.
    pub fn next_moves_the_key(&self) -> bool {
        let Some((folder, key)) = self.coming() else { return false };
        let inner = self.lock();
        let folder = folder.to_string_lossy();
        if inner.loaded.as_deref() != Some(&*folder) {
            return false;
        }
        let is = self.engine.project().key.key();
        let to = key.or_else(|| inner.moved.get(&*folder).map(|(from, _)| *from));
        to.is_some_and(|to| is.is_none_or(|is| is.root != to.root))
    }

    /// The song after the current one: its folder, and the key its entry names.
    fn coming(&self) -> Option<(std::path::PathBuf, Option<Key>)> {
        let (was, held) = {
            let inner = self.lock();
            (inner.stage.performance.clone()?, inner.resolved.clone())
        };
        let resolved = self.look(held.as_ref(), &was.setlist).ok()?;
        let now = was.follow(&resolved)?;
        let next = if Self::stands_next(&was, &now, held.as_ref(), &resolved) {
            now.current
        } else {
            now.next()?
        };
        match resolved.find(next)? {
            (
                setlist::Entry {
                    piece: Piece::Song { key, .. },
                    ..
                },
                Availability::Here { folder, .. },
            ) => Some((std::path::PathBuf::from(folder), *key)),
            _ => None,
        }
    }

    /// `setlist` as it is now. One that doesn't read (deleted, or half
    /// synced) is the one `held`, and so is a song of it that isn't found
    /// though its session is still there: the set plays on.
    fn look(&self, held: Option<&Resolved>, setlist: &setlist::SetlistId) -> Result<Resolved, setlist::SetlistError> {
        let held = held.filter(|held| held.setlist.id == *setlist);
        let mut resolved = match (self.store.resolve(setlist.clone()), held) {
            (Ok(resolved), _) => resolved,
            (Err(_), Some(held)) => return Ok(held.clone()),
            (Err(why), None) => return Err(why),
        };
        let Some(held) = held else { return Ok(resolved) };
        for (entry, found) in resolved.setlist.entries.iter().zip(&mut resolved.availability) {
            if matches!(found, Availability::NotHere(why) if *why != setlist::NotHere::NoSession)
                && let Some((was, here @ Availability::Here { folder, .. })) = held.find(entry.id)
                && was.song() == entry.song()
                && Path::new(folder).is_dir()
            {
                *found = here.clone();
            }
        }
        Ok(resolved)
    }

    /// Whether the song next is the one `now` stands on: the one played is
    /// gone from the setlist, or another is in its place.
    fn stands_next(was: &Performance, now: &Performance, held: Option<&Resolved>, resolved: &Resolved) -> bool {
        if was.current != now.current {
            return !was.comes_before(now.current);
        }
        let song = |resolved: &Resolved| resolved.find(now.current).and_then(|(entry, _)| entry.song().cloned());
        held.and_then(song).is_some_and(|was| song(resolved) != Some(was))
    }

    /// Whether the song open takes a key its setlist named while it played.
    pub fn is_edited(&self) -> bool {
        self.lock().edited
    }

    /// The open setlist was edited: the song loaded goes to the key its
    /// entry names now, so Play plays it. Not while it plays (the band's
    /// tracks would jump a key): then once it's asked again, stopped
    /// ([`is_edited`](Self::is_edited)).
    pub fn take_edits(&self) -> Result<(), PerformError> {
        let mut inner = self.lock();
        let Some(performance) = inner.stage.performance.clone() else {
            return Ok(());
        };
        let resolved = self.look(inner.resolved.as_ref(), &performance.setlist)?;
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
        self.take_stems(&mut inner, &resolved);
        // The songs it has now that it hadn't are made ready too.
        let had = Self::folders(inner.resolved.as_ref());
        let mut new = Self::folders(Some(&resolved));
        new.retain(|folder| !had.contains(folder) && !inner.readied.contains(folder));
        if !new.is_empty() {
            self.engine.prepare_more(&new);
            inner.readied.extend(new);
        }
        let held = inner.resolved.replace(resolved.clone());
        self.stands_at(&inner, performance.current);
        inner.resolved = held;
        let (Some(now), was) = (named(&resolved), inner.resolved.as_ref().and_then(named)) else {
            inner.was_edited |= std::mem::take(&mut inner.edited);
            return Ok(());
        };
        // Another song in the place of the one played: gone to by next.
        if was.as_ref().is_some_and(|was| was.0 != now.0) {
            inner.was_edited |= std::mem::take(&mut inner.edited);
            return Ok(());
        }
        let edited = std::mem::take(&mut inner.was_edited) || inner.edited || was.as_ref() != Some(&now);
        inner.resolved = Some(resolved);
        inner.edited = edited && self.engine.playing();
        // Another song opened by hand since stays open.
        if !edited || inner.edited || inner.loaded.as_deref() != Some(now.0.as_str()) || !self.engine.is_open(Path::new(&now.0)) {
            return Ok(());
        }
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

    /// The next frame something happens on (a queued hand-over, a move
    /// within the song), or is to be looked at again; if any.
    pub fn next_boundary(&self) -> Option<u64> {
        let inner = self.lock();
        let rate = self.engine.rate();
        let hands_over = inner
            .set
            .playing
            .zip(inner.set.queued)
            .map(|(playing, queued)| queued.frame.unwrap_or_else(|| playing.frame_of(queued.at, rate)));
        let performance = inner.stage.performance.as_ref();
        let moves = performance
            .is_some_and(|performance| performance.queued.is_some() || Self::is_live(&inner, performance))
            .then(|| Self::moves_on(&inner).unwrap_or(inner.now + u64::from(rate) / 8));
        hands_over.into_iter().chain(moves).min()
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

    /// Tell the engine the set stands on `entry`.
    fn stands_at(&self, inner: &Inner, entry: EntryId) {
        let Some(resolved) = inner.resolved.as_ref() else { return };
        let from = resolved.setlist.entries.iter().position(|at| at.id == entry).unwrap_or(0);
        let coming: Vec<std::path::PathBuf> = resolved.availability.iter().skip(from).filter_map(Self::folder_of).collect();
        self.engine.stands_at(&coming);
    }

    fn folder_of(found: &Availability) -> Option<std::path::PathBuf> {
        match found {
            Availability::Here { folder, .. } => Some(std::path::PathBuf::from(folder)),
            _ => None,
        }
    }

    /// The session folder of `song` in the set open.
    fn song_folder(inner: &Inner, song: PlayingId) -> Result<std::path::PathBuf, SetError> {
        inner
            .resolved
            .as_ref()
            .and_then(|resolved| resolved.find(EntryId(song.0)))
            .and_then(|(_, found)| Self::folder_of(found))
            .ok_or(SetError::NotHere { song })
    }

    /// The session folders of the setlist open that are here, in order.
    fn folders(resolved: Option<&Resolved>) -> Vec<std::path::PathBuf> {
        resolved
            .into_iter()
            .flat_map(|resolved| &resolved.availability)
            .filter_map(Self::folder_of)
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
                .map(|performance| self.look(inner.resolved.as_ref(), &performance.setlist))
                .transpose()?,
            PerformAction::CloseSetlist
            | PerformAction::PlaySetlist
            | PerformAction::StopSetlist
            | PerformAction::SetLive { .. }
            | PerformAction::Hear { .. }
            | PerformAction::VampSection
            | PerformAction::ReleaseVamp
            | PerformAction::JumpToSection { .. }
            | PerformAction::NextSection { .. }
            | PerformAction::PreviousSection { .. }
            | PerformAction::RepeatSection
            | PerformAction::SkipSection
            | PerformAction::StopSetAt { .. }
            | PerformAction::CountIn { .. }
            | PerformAction::CancelQueued
            | PerformAction::SetStemMute { .. }
            | PerformAction::SetStemLevel { .. }
            | PerformAction::ResetStems
            | PerformAction::StartPad
            | PerformAction::StopPad { .. }
            | PerformAction::SetPadLevel { .. }
            | PerformAction::NudgeTempo { .. }
            | PerformAction::ResetTempo => None,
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
        let action = match (&action, &was, &stage.performance, &resolved) {
            (PerformAction::NextSong, Some(was), Some(now), Some(resolved))
                if Self::stands_next(was, now, inner.resolved.as_ref(), resolved) =>
            {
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
            // Else as the setlist says: not as the one before was, when the
            // engine has been told to hear the next one otherwise.
            let own = inner
                .resolved
                .as_ref()
                .map_or(setlist::Hearing::Stems, |set| set.setlist.details.hear);
            let now = self.engine.hearing();
            performance.hearing = if now.is_reference() { now } else { own };
            self.engine.hear(performance.hearing);
        }
        let playing = inner.set.playing.is_some();
        match (&action, next.performance.clone()) {
            (PerformAction::CloseSetlist, _) | (_, None) => {
                if let Some(mut left) = was {
                    self.drop_moves(&mut inner, &mut left);
                }
                if playing {
                    inner.set = inner.set.apply(&SetAction::StopSong, inner.now, rate).map_err(set_refused)?;
                }
                self.engine.stop();
                self.leave_live(&mut inner);
                inner.resolved = None;
            }
            (PerformAction::OpenSetlist { .. }, Some(mut performance)) => {
                if playing {
                    inner.set = inner.set.apply(&SetAction::StopSong, inner.now, rate).map_err(set_refused)?;
                }
                // Started at the transport too: the set opened waits for Play.
                if self.engine.playing() {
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
                if let Some(mut left) = was {
                    self.drop_moves(&mut inner, &mut left);
                }
                self.engine.locate(span.start, false).map_err(stage_error(""))?;
                self.arrive(&mut inner, &mut performance);
                next.performance = Some(performance);
                // Every song of it made ready, the open one first loaded.
                self.engine.prepare(&Self::folders(inner.resolved.as_ref()));
                inner.readied.clear();
            }
            (PerformAction::NextSong | PerformAction::PreviousSong | PerformAction::GoToSong { .. }, Some(mut performance)) => {
                let span = self.go(&mut inner, performance.current)?;
                self.drop_moves(&mut inner, &mut performance);
                // Stopped while it opened, it stays stopped.
                let stopped = playing && !self.engine.playing();
                if stopped {
                    inner.set = inner.set.apply(&SetAction::StopSong, inner.now, rate).map_err(set_refused)?;
                }
                if playing && !stopped {
                    self.play_from_start(&mut inner, &performance, span)?;
                } else {
                    self.engine.locate(span.start, false).map_err(stage_error(""))?;
                }
                self.arrive(&mut inner, &mut performance);
                next.performance = Some(performance);
            }
            (PerformAction::PlaySetlist, Some(performance)) => {
                // Started at the transport, it plays already.
                if !playing && !self.engine.playing() {
                    let span = self.span_of(&inner, performance.current);
                    self.play_from_start(&mut inner, &performance, span)?;
                }
            }
            (PerformAction::StopSetlist, Some(mut performance)) => {
                self.drop_moves(&mut inner, &mut performance);
                next.performance = Some(performance);
                if playing {
                    inner.set = inner.set.apply(&SetAction::StopSong, inner.now, rate).map_err(set_refused)?;
                }
                self.engine.stop();
            }
            (PerformAction::SetLive { .. }, Some(performance)) => {
                if playing {
                    self.queue_again(&mut inner, &performance)?;
                }
            }
            (
                PerformAction::VampSection
                | PerformAction::ReleaseVamp
                | PerformAction::JumpToSection { .. }
                | PerformAction::NextSection { .. }
                | PerformAction::PreviousSection { .. }
                | PerformAction::RepeatSection
                | PerformAction::SkipSection
                | PerformAction::StopSetAt { .. }
                | PerformAction::CountIn { .. }
                | PerformAction::CancelQueued,
                Some(performance),
            ) => {
                let within = self.within(&mut inner, &action, performance)?;
                next.performance = Some(within);
            }
            (
                PerformAction::SetStemMute { .. }
                | PerformAction::SetStemLevel { .. }
                | PerformAction::ResetStems
                | PerformAction::StartPad
                | PerformAction::StopPad { .. }
                | PerformAction::SetPadLevel { .. }
                | PerformAction::NudgeTempo { .. }
                | PerformAction::ResetTempo,
                Some(performance),
            ) => {
                next.performance = Some(self.live(&mut inner, &action, performance)?);
            }
            (PerformAction::Hear { by }, Some(performance)) => {
                if self.engine.hearing() != *by {
                    self.engine.hear(*by);
                    // Every song made ready again, as it's now heard.
                    self.engine.prepare(&Self::folders(inner.resolved.as_ref()));
                    inner.readied.clear();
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
                let mut arrived = None;
                if let Some(performance) = inner.stage.performance.clone() {
                    let mut performance = Performance {
                        current: EntryId(song.0),
                        ..performance
                    };
                    let span = self
                        .enter(&mut inner, performance.current)
                        .map_err(|_| SetError::NotHere { song })?;
                    self.drop_moves(&mut inner, &mut performance);
                    at = at.max(span.start);
                    arrived = Some(performance);
                }
                self.engine.locate(at, true).map_err(|_| SetError::NotHere { song })?;
                if let Some(mut performance) = arrived {
                    self.arrive(&mut inner, &mut performance);
                    inner.stage.performance = Some(performance);
                }
            }
            SetAction::StopSong => {
                if let Some(mut performance) = inner.stage.performance.clone() {
                    self.drop_moves(&mut inner, &mut performance);
                    inner.stage.performance = Some(performance);
                }
                self.engine.stop();
            }
            SetAction::QueueSong { .. } | SetAction::Unqueue => {}
            SetAction::PrepareSong { song } => {
                let folder = Self::song_folder(&inner, song)?;
                self.engine
                    .prepare_song(&folder)
                    .map_err(|NoRoom { needs, has }| SetError::OverBudget { needs, has })?;
            }
            SetAction::ReleaseSong { song } => {
                let folder = Self::song_folder(&inner, song)?;
                if self.engine.is_open(&folder) {
                    return Err(SetError::StillSounding { song });
                }
                let holding = self.engine.holding();
                if !holding.songs.iter().any(|held| held.folder == folder && held.prepared.is_held()) {
                    return Err(SetError::NotPrepared { song });
                }
                self.engine.release_song(&folder);
            }
            SetAction::SetMemoryBudget { bytes } => self.engine.set_memory_budget(bytes),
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

    fn prepared(&self) -> SetPrepared {
        let Holding { budget, used, songs } = self.engine.holding();
        let inner = self.lock();
        let entries = inner
            .resolved
            .iter()
            .flat_map(|resolved| resolved.setlist.entries.iter().zip(&resolved.availability));
        let songs = entries
            .filter_map(|(entry, found)| {
                let folder = Self::folder_of(found)?;
                let held = songs.iter().find(|held| held.folder == folder);
                Some(PreparedSong {
                    song: PlayingId(entry.id.0),
                    bytes: held.and_then(|held| held.bytes),
                    prepared: held.map(|held| held.prepared.clone()).unwrap_or_default(),
                })
            })
            .collect();
        SetPrepared { budget, used, songs }
    }
}

#[cfg(test)]
mod tests;
