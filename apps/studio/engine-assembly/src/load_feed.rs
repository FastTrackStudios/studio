//! The engine's load feed: what opening a session is doing right now, as
//! the `loading` contract counts it. The open reports into it as it works
//! (the history read, each media file, each effect made, each failure),
//! and anyone reads it: the splash window, a window over which the load
//! shows in place, an agent (`Engine::loading`).
//!
//! The feed is a channel of its own, not the logs: its reports are counted
//! by the contract's rules, and the spans around the work time it.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use jobs::{JobId, Jobs as _, JobsRef};
use loading::{Opening, Problem, ProblemKind, Progress, Report, Stage, StageState};
use media::{MediaError, MediaId, MediaInfo, MediaStore};
use project::ProjectState;

/// The load going on, or the last one, and how many times it changed.
#[derive(Clone)]
pub struct Feed {
    shared: Arc<Shared>,
}

/// How many media files are still loading in the background, or have ended
/// loading and aren't followed yet.
pub(crate) type MediaPending = Arc<dyn Fn() -> usize + Send + Sync>;

struct Shared {
    progress: Mutex<Loaded>,
    /// The store's loads still going (`wait_on_media`): a load isn't over,
    /// nor its media stage done, while any is.
    media_pending: Mutex<Option<MediaPending>>,
    /// A finish held back for media still loading.
    finish_held: std::sync::atomic::AtomicBool,
    /// The media stage held open by `engine_done` for media still loading.
    media_held: std::sync::atomic::AtomicBool,
    /// Held while [`Feed::media_arrived`] looks whether anything is still on
    /// its way and lets go what was held for it: one at a time.
    arriving: Mutex<()>,
    /// Bumped on every change: a reader redraws when it moves.
    version: AtomicU64,
    clock: Instant,
    /// Where audio still loading once the song is on screen is said, and the
    /// job saying it now.
    jobs: Option<JobsRef>,
    behind: Mutex<Option<JobId>>,
}

/// The job that says a song on screen isn't all loaded yet: the status line
/// counts its files.
pub const LOADING_AUDIO: &str = "Loading audio";

#[derive(Default)]
struct Loaded {
    progress: Option<Progress>,
    /// What was reported once in this load: a file followed again isn't
    /// counted again.
    seen: HashSet<(Stage, String)>,
    /// The session file being read, and its size: counted once it's read.
    reading: Option<(String, u64)>,
}

impl Default for Feed {
    fn default() -> Feed {
        Feed::new(None)
    }
}

impl Feed {
    /// A feed that says on `jobs` what loads behind a song on screen.
    pub(crate) fn telling(jobs: JobsRef) -> Feed {
        Feed::new(Some(jobs))
    }

    fn new(jobs: Option<JobsRef>) -> Feed {
        Feed {
            shared: Arc::new(Shared {
                progress: Mutex::new(Loaded::default()),
                media_pending: Mutex::new(None),
                finish_held: std::sync::atomic::AtomicBool::new(false),
                media_held: std::sync::atomic::AtomicBool::new(false),
                arriving: Mutex::new(()),
                version: AtomicU64::new(0),
                clock: Instant::now(),
                jobs,
                behind: Mutex::new(None),
            }),
        }
    }
}

impl Feed {
    fn behind(&self) -> std::sync::MutexGuard<'_, Option<JobId>> {
        self.shared.behind.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The song being loaded is on screen: until all its audio is in, a job
    /// says so ([`LOADING_AUDIO`]).
    pub fn on_screen(&self) {
        let Some(jobs) = &self.shared.jobs else { return };
        let mut behind = self.behind();
        if behind.is_none() && self.loading() && !self.is(Stage::Media, StageState::Done) {
            *behind = Some(jobs.start(LOADING_AUDIO.into(), 0, false));
        }
        drop(behind);
        self.count_behind();
    }

    /// The job for what's behind, as far as it is: over once the audio is in.
    fn count_behind(&self) {
        let Some(jobs) = &self.shared.jobs else { return };
        let mut behind = self.behind();
        let Some(job) = *behind else { return };
        let media = self
            .progress()
            .filter(|load| !load.finished())
            .map(|load| load.stage(Stage::Media).clone());
        match media.filter(|media| !matches!(media.state, StageState::Done | StageState::Skipped)) {
            Some(media) => {
                // Its own job, and it's finished only here: it's on the board.
                let _ = jobs.progress(job, media.done.min(media.total), media.total);
            }
            None => {
                jobs.finish(job);
                *behind = None;
            }
        }
    }

    /// The feed's clock: milliseconds since it was made. Every `Progress`'s
    /// times are on it.
    pub fn now_ms(&self) -> f64 {
        self.shared.clock.elapsed().as_secs_f64() * 1_000.0
    }

    fn loaded(&self) -> std::sync::MutexGuard<'_, Loaded> {
        self.shared.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A load of `name` begins (the one before it, finished or not, is let go).
    pub fn begin(&self, name: &str, opening: Opening) {
        let now = self.now_ms();
        let _arriving = self.shared.arriving.lock().unwrap_or_else(PoisonError::into_inner);
        let mut loaded = self.loaded();
        loaded.progress = Some(Progress::began(name, opening, now));
        self.shared.finish_held.store(false, Ordering::Release);
        self.shared.media_held.store(false, Ordering::Release);
        loaded.seen.clear();
        loaded.reading = None;
        drop(loaded);
        // The last one's audio, if some was still coming, is for nobody now.
        if let (Some(jobs), Some(job)) = (&self.shared.jobs, self.behind().take()) {
            jobs.finish(job);
        }
        self.shared.version.fetch_add(1, Ordering::Release);
        tracing::info!(load.name = name, ?opening, "load.began");
    }

    /// A load of `name` begins unless one is going on already (whoever began
    /// that one finishes it). Whether this one began.
    pub fn begin_unless_loading(&self, name: &str, opening: Opening) -> bool {
        if self.loading() {
            return false;
        }
        self.begin(name, opening);
        true
    }

    /// Whether a load is going on.
    pub fn loading(&self) -> bool {
        self.loaded().progress.as_ref().is_some_and(|progress| !progress.finished())
    }

    /// `report`, counted if a load is going on (refused reports are dropped:
    /// a late file once the load is over isn't part of it).
    pub fn report(&self, report: Report) {
        let is_of_the_audio = matches!(
            report,
            Report::Finished
                | Report::Stage { stage: Stage::Media, .. }
                | Report::StageDone { stage: Stage::Media }
                | Report::Item { stage: Stage::Media, .. }
        );
        let now = self.now_ms();
        let mut loaded = self.loaded();
        let Some(progress) = loaded.progress.as_ref().filter(|progress| !progress.finished()) else {
            return;
        };
        match progress.apply(&report, now) {
            Ok(next) => {
                if next.finished() {
                    tracing::info!(
                        load.name = %next.name,
                        load.ms = now - next.started_ms,
                        load.problems = next.problem_count(),
                        load.media = next.stage(Stage::Media).done,
                        load.media_bytes = next.stage(Stage::Media).bytes,
                        load.effects = next.stage(Stage::Effects).done,
                        load.instruments = next.stage(Stage::Instruments).done,
                        "load.finished"
                    );
                }
                loaded.progress = Some(next);
            }
            Err(why) => {
                tracing::debug!(%why, ?report, "load report refused");
                return;
            }
        }
        drop(loaded);
        self.shared.version.fetch_add(1, Ordering::Release);
        if is_of_the_audio {
            self.count_behind();
        }
    }

    /// `name` in `stage` done, counted once in this load however often
    /// it's followed.
    pub fn item_once(&self, stage: Stage, name: &str, bytes: u64) {
        if !self.loading() || !self.loaded().seen.insert((stage, name.to_owned())) {
            return;
        }
        self.report(Report::Item {
            stage,
            name: name.to_owned(),
            bytes,
        });
    }

    /// `item` in `stage` didn't load, `kind` of problem: reported once.
    pub fn problem_once(&self, stage: Stage, item: &str, kind: ProblemKind, why: String) {
        if !self.loading() || !self.loaded().seen.insert((stage, format!("problem:{item}"))) {
            return;
        }
        self.report(Report::Problem {
            stage,
            problem: Problem {
                item: item.to_owned(),
                kind,
                why,
            },
        });
    }

    /// The load is over: at once, or, while media still loads in the
    /// background, when the last of it arrives ([`media_arrived`](Self::media_arrived)).
    pub fn finish(&self) {
        self.shared.finish_held.store(true, Ordering::Release);
        self.media_arrived();
    }

    /// Where to ask how many media files are still loading.
    pub(crate) fn wait_on_media(&self, pending: MediaPending) {
        *self.shared.media_pending.lock().unwrap_or_else(PoisonError::into_inner) = Some(pending);
    }

    fn media_loading(&self) -> bool {
        let pending = self.shared.media_pending.lock().unwrap_or_else(PoisonError::into_inner).clone();
        pending.is_some_and(|pending| pending() > 0)
    }

    /// Media loaded in the background arrived: with none left, the media
    /// stage is done and a finish held back for it happens. Whoever holds
    /// something back calls it after: the last file may have arrived in
    /// between, and then nobody else will. One at a time, so of the two the
    /// second sees what the first did.
    pub(crate) fn media_arrived(&self) {
        let _arriving = self.shared.arriving.lock().unwrap_or_else(PoisonError::into_inner);
        if self.media_loading() {
            return;
        }
        if self.shared.media_held.swap(false, Ordering::AcqRel) {
            self.report(Report::StageDone { stage: Stage::Media });
        }
        if self.shared.finish_held.swap(false, Ordering::AcqRel) {
            self.report(Report::Finished);
        }
    }

    /// The load going on, or the last one.
    pub fn progress(&self) -> Option<Progress> {
        self.loaded().progress.clone()
    }

    /// Changed when the progress does.
    pub fn version(&self) -> u64 {
        self.shared.version.load(Ordering::Acquire)
    }

    /// Whether `stage` of the load going on is `state`.
    fn is(&self, stage: Stage, state: StageState) -> bool {
        self.loaded()
            .progress
            .as_ref()
            .is_some_and(|progress| !progress.finished() && progress.stage(stage).state == state)
    }

    /// Whether `stage` of the load going on hasn't been reached yet.
    fn waiting(&self, stage: Stage) -> bool {
        self.is(stage, StageState::Waiting)
    }

    /// The session's `name` file, `bytes` long, is being read: named on the
    /// splash while it is, counted once it's read ([`Feed::plan`]).
    pub(crate) fn reading(&self, name: &str, bytes: u64) {
        if !self.waiting(Stage::Reading) {
            return;
        }
        self.report(Report::Stage {
            stage: Stage::Reading,
            total: 1,
        });
        self.report(Report::Working {
            stage: Stage::Reading,
            name: name.to_owned(),
        });
        self.loaded().reading = Some((name.to_owned(), bytes));
    }

    /// The load going on is of `name`.
    pub(crate) fn named(&self, name: &str) {
        let mut loaded = self.loaded();
        if let Some(progress) = loaded.progress.as_mut().filter(|progress| !progress.finished()) {
            progress.name = name.to_owned();
        }
        drop(loaded);
        self.shared.version.fetch_add(1, Ordering::Release);
    }

    /// What reading `folder`'s session takes in, named while it's read: its
    /// history, else its text.
    pub(crate) fn reading_folder(&self, folder: &Path) {
        let history = folder.join(session_history::HISTORY);
        let read = if history.exists() {
            history
        } else {
            let name = folder
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            folder.join(format!("{name}.{}", session_history::EXTENSION))
        };
        let bytes = std::fs::metadata(&read).map_or(0, |found| found.len());
        self.reading(&file_name(&MediaId(read.display().to_string())), bytes);
    }

    /// `open` of the session in `folder`, as a load: begun unless one is
    /// going on (whoever began that one finishes it), its read named, a
    /// refusal kept as a problem, the engine's stages done after, and
    /// finished here if begun here.
    pub(crate) fn session<T, E: std::fmt::Display>(
        &self,
        folder: &Path,
        opening: Opening,
        open: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let name = folder
            .file_name()
            .map_or_else(|| folder.display().to_string(), |name| name.to_string_lossy().into_owned());
        let own = self.begin_unless_loading(&name, opening);
        if !own {
            // Begun by someone who didn't know its name (a setlist's next song).
            self.named(&name);
        }
        self.reading_folder(folder);
        let opened = open();
        if let Err(why) = &opened {
            self.problem_once(Stage::Reading, &name, ProblemKind::Unreadable, why.to_string());
        }
        self.engine_done();
        if own {
            self.finish();
        }
        opened
    }

    /// The project is read and worked out: say so, and how much of each
    /// later stage `project` has, once in a load. Media, effects and
    /// instruments are counted by the mix as it gets to them
    /// ([`Feed::plan_media`], [`Feed::plan_effects`]).
    #[tracing::instrument(skip_all, name = "load_feed.plan")]
    pub(crate) fn plan(&self, project: &ProjectState) {
        if !self.waiting(Stage::Lighting) {
            return;
        }
        let read = self.loaded().reading.take();
        if let Some((name, bytes)) = read {
            self.item_once(Stage::Reading, &name, bytes);
        }
        self.report(Report::StageDone { stage: Stage::Reading });
        self.report(Report::StageDone { stage: Stage::Building });
        self.report(Report::Stage {
            stage: Stage::Lighting,
            total: lit_tracks(project),
        });
        // The engine reads no charts when a song opens: the chart view does.
        self.report(Report::Stage {
            stage: Stage::Charts,
            total: 0,
        });
    }

    /// The mix is about to make `effects` effects and `instruments`
    /// instruments: their stages' totals, the first time in a load once the
    /// project is read (the mix follows the song it's leaving first).
    pub(crate) fn plan_effects(&self, effects: u64, instruments: u64) {
        if !self.is(Stage::Reading, StageState::Done) {
            return;
        }
        if self.waiting(Stage::Effects) {
            self.report(Report::Stage {
                stage: Stage::Effects,
                total: effects,
            });
        }
        if self.waiting(Stage::Instruments) {
            self.report(Report::Stage {
                stage: Stage::Instruments,
                total: instruments,
            });
        }
    }

    /// The audio players are about to open `files` (each named once, as
    /// they're reported: [`file_name`]): the media stage's total, the first
    /// time in a load once the project is read.
    pub(crate) fn plan_media<'a>(&self, files: impl IntoIterator<Item = &'a MediaId>) {
        if !self.is(Stage::Reading, StageState::Done) || !self.waiting(Stage::Media) {
            return;
        }
        let names: HashSet<String> = files.into_iter().map(file_name).collect();
        self.report(Report::Stage {
            stage: Stage::Media,
            total: names.len() as u64,
        });
    }

    /// The engine's part of the load is over: every stage it reports done
    /// (what the app still does, its windows, is the app's to report).
    pub(crate) fn engine_done(&self) {
        for stage in [
            Stage::Reading,
            Stage::Building,
            Stage::Media,
            Stage::Effects,
            Stage::Instruments,
            Stage::Lighting,
            Stage::Charts,
        ] {
            if self.is(stage, StageState::Skipped) {
                continue;
            }
            // Media may still load in the background: done when it has arrived.
            if stage == Stage::Media {
                self.shared.media_held.store(true, Ordering::Release);
                self.media_arrived();
                self.on_screen();
                continue;
            }
            self.report(Report::StageDone { stage });
        }
    }
}

/// The tracks with lighting on them in `project`.
fn lit_tracks(project: &ProjectState) -> u64 {
    project
        .items
        .all()
        .iter()
        .filter(|item| item.kind == lighting_item::KIND)
        .map(|item| item.track)
        .collect::<HashSet<_>>()
        .len() as u64
}

/// What a person calls a media file: its name, without its folders.
pub(crate) fn file_name(id: &MediaId) -> String {
    Path::new(&id.0)
        .file_name()
        .map_or_else(|| id.0.clone(), |name| name.to_string_lossy().into_owned())
}

/// A media store that reports each file it loads into the feed: its name
/// and size, or why it couldn't be read. Everything else passes through.
pub(crate) struct Reporting {
    pub(crate) inner: editing_engine::GlueFiles,
    pub(crate) feed: Feed,
    pub(crate) folder: Mutex<PathBuf>,
}

impl Reporting {
    /// `id` is ready to play: counted once, by name, with its size on disk.
    fn reached(&self, id: &MediaId) {
        let path = self.folder.lock().unwrap_or_else(PoisonError::into_inner).join(&id.0);
        let bytes = std::fs::metadata(path).map_or(0, |found| found.len());
        self.feed.item_once(Stage::Media, &file_name(id), bytes);
    }
}

impl Reporting {
    /// `id` couldn't be loaded: said, and counted as reached, so the bar
    /// still gets there.
    fn failed(&self, id: &MediaId, why: &MediaError) {
        let kind = match why {
            MediaError::NotFound { .. } => ProblemKind::Missing,
            MediaError::Unreadable { .. } => ProblemKind::Unreadable,
        };
        let name = file_name(id);
        self.feed.problem_once(Stage::Media, &name, kind, why.to_string());
        self.feed.item_once(Stage::Media, &name, 0);
    }
}

impl MediaStore for Reporting {
    fn load(&self, id: MediaId) -> Result<MediaInfo, MediaError> {
        let loaded = self.inner.load(id.clone());
        if self.feed.loading() {
            match &loaded {
                Ok(_) => self.reached(&id),
                Err(why) => self.failed(&id, why),
            }
        }
        loaded
    }

    fn load_later(&self, id: MediaId) -> media::Loading {
        // Reported when it ends: a load still going is asked about again
        // when it does (the players follow again), and reported then.
        let loading = self.inner.load_later(id.clone());
        if self.feed.loading() {
            match &loading {
                media::Loading::Ready => self.reached(&id),
                media::Loading::Failed { why } => self.failed(&id, why),
                media::Loading::Pending => {}
            }
        }
        loading
    }

    fn on_loaded(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.inner.on_loaded(wake);
    }

    fn loads_pending(&self) -> usize {
        self.inner.loads_pending()
    }

    fn loads_ended(&self) -> u64 {
        self.inner.loads_ended()
    }

    fn wait_loaded(&self, most: std::time::Duration) -> bool {
        self.inner.wait_loaded(most)
    }

    fn audio(&self, id: MediaId) -> Option<Arc<media::Decoded>> {
        self.inner.audio(id)
    }

    fn set_folder(&self, folder: String) {
        *self.folder.lock().unwrap_or_else(PoisonError::into_inner) = PathBuf::from(&folder);
        self.inner.set_folder(folder);
    }

    fn stream(&self, id: MediaId, from: u64, way: media::Way) -> Option<Arc<media::Window>> {
        // A long file streams instead of loading: opened is reached (one
        // that won't open is loaded next, and reports why there).
        let window = self.inner.stream(id.clone(), from, way);
        if window.is_some() && self.feed.loading() {
            self.reached(&id);
        }
        window
    }

    fn underruns(&self) -> u64 {
        self.inner.underruns()
    }

    fn read(&self, id: MediaId) -> Result<Box<dyn media::Frames>, MediaError> {
        self.inner.read(id)
    }

    fn availability(&self, id: MediaId) -> media::Availability {
        self.inner.availability(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The store the engine hands out while a song loads keeps the media
    // contract's promises: reporting changes what the feed shows, never
    // what a load returns.
    media_conformance::suite!(|rate| {
        let feed = Feed::default();
        feed.begin("Song", Opening::Session);
        Reporting {
            inner: editing_engine::with_glue_files(
                Arc::new(media_store::FileStore::new(time::SampleRate::constant(rate))),
                audio_item_player::glue::render,
                |rate| Arc::new(media_store::FileStore::new(rate)),
                None,
            ),
            feed,
            folder: Mutex::new(PathBuf::new()),
        }
    });

    /// A load whose last file arrives while `act` asks whether any is still
    /// on its way: on its thread, given the time to be done with it before
    /// the answer (one) is back.
    fn last_file_arrives_during(act: fn(&Feed)) -> Progress {
        let feed = Feed::default();
        feed.begin("Song", Opening::Session);
        let last_file = Arc::new(Mutex::new(None));
        let (arriving, thread) = (feed.clone(), last_file.clone());
        let on_its_way = std::sync::atomic::AtomicUsize::new(1);
        feed.wait_on_media(Arc::new(move || {
            let was = on_its_way.swap(0, Ordering::SeqCst);
            if was > 0 {
                let (feed, (done, arrived)) = (arriving.clone(), std::sync::mpsc::channel());
                *thread.lock().unwrap() = Some(std::thread::spawn(move || {
                    feed.media_arrived();
                    let _ = done.send(()); // Nobody waits for it once it's this late.
                }));
                let _ = arrived.recv_timeout(std::time::Duration::from_millis(200));
            }
            was
        }));
        act(&feed);
        let thread = last_file.lock().unwrap().take().expect("it arrived");
        thread.join().unwrap();
        feed.progress().expect("a load")
    }

    #[test]
    fn a_load_finished_while_its_last_file_arrives_is_over() {
        let progress = last_file_arrives_during(Feed::finish);
        assert!(progress.finished(), "{progress:?}");
    }

    #[test]
    fn a_media_stage_done_while_its_last_file_arrives_is_done() {
        let progress = last_file_arrives_during(Feed::engine_done);
        assert_eq!(progress.stage(Stage::Media).state, StageState::Done, "{progress:?}");
    }

    #[test]
    fn a_load_counts_each_file_once_and_keeps_its_problems_going_on() {
        let feed = Feed::default();
        feed.begin("Song", Opening::Session);
        feed.report(Report::Stage {
            stage: Stage::Media,
            total: 2,
        });
        feed.item_once(Stage::Media, "Kick.wav", 10);
        feed.item_once(Stage::Media, "Kick.wav", 10);
        feed.problem_once(Stage::Media, "Gone.wav", ProblemKind::Missing, "no file".into());
        feed.item_once(Stage::Media, "Gone.wav", 0);
        let progress = feed.progress().expect("a load");
        assert_eq!((progress.stage(Stage::Media).done, progress.stage(Stage::Media).bytes), (2, 10));
        assert_eq!(progress.problems.len(), 1);
        assert!(feed.loading());
        let before = feed.version();
        feed.finish();
        assert!(!feed.loading() && feed.version() > before);
        // Nothing after the load counts in it.
        feed.item_once(Stage::Media, "Late.wav", 1);
        assert_eq!(feed.progress().unwrap().stage(Stage::Media).done, 2);
    }

    /// Playing while the rest of the audio loads doesn't claim it's all
    /// there: the status line counts it, till the last file is in.
    #[test]
    fn audio_still_loading_behind_a_song_on_screen_is_a_job_until_it_is_in() {
        let jobs: JobsRef = Arc::new(job_board::EngineJobs::new());
        let feed = Feed::telling(jobs.clone());
        let told = || {
            jobs.list()
                .into_iter()
                .map(|job| (job.label, job.done, job.total))
                .collect::<Vec<_>>()
        };
        let on_its_way = Arc::new(std::sync::atomic::AtomicUsize::new(2));
        let pending = on_its_way.clone();
        feed.wait_on_media(Arc::new(move || pending.load(Ordering::SeqCst)));
        feed.begin("Song", Opening::Session);
        assert_eq!(told(), [], "the load is laid over the window");
        feed.on_screen();
        assert_eq!(told(), [(LOADING_AUDIO.to_owned(), 0, 0)]);
        feed.report(Report::Stage {
            stage: Stage::Media,
            total: 3,
        });
        feed.item_once(Stage::Media, "Kick.wav", 10);
        feed.engine_done();
        feed.finish();
        assert_eq!(told(), [(LOADING_AUDIO.to_owned(), 1, 3)]);
        assert!(feed.loading(), "two files are still to come");
        feed.item_once(Stage::Media, "Bass.wav", 10);
        assert_eq!(told(), [(LOADING_AUDIO.to_owned(), 2, 3)]);
        on_its_way.store(0, Ordering::SeqCst);
        feed.media_arrived();
        assert_eq!(told(), [], "all in");
        assert!(!feed.loading());
        // Another song opened over one still loading: only the new one is said.
        on_its_way.store(1, Ordering::SeqCst);
        for name in ["Song", "Next"] {
            feed.begin(name, Opening::Session);
            assert_eq!(told(), [], "{name}");
            feed.on_screen();
        }
        assert_eq!(told().len(), 1);
    }

    #[test]
    fn a_load_begun_by_someone_else_is_theirs_to_finish() {
        let feed = Feed::default();
        assert!(feed.begin_unless_loading("Song", Opening::Session));
        assert!(!feed.begin_unless_loading("Other", Opening::Session));
        assert_eq!(feed.progress().unwrap().name, "Song");
    }
}
