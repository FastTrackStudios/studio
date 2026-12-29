//! What a song keeps as it's left: for another song, or for good as the app
//! ends. Its recording stopped and in it, what was done in plug-ins' windows,
//! and a folder of its own for a song that never had one (a REAPER project
//! imported): without one it's only in memory.

#[allow(unused_imports)]
use crate::*;

use std::time::{Duration, Instant};

use session::SessionHost as _;

type ChooseFolder = dyn Fn(Option<&str>) -> PathBuf + Send + Sync;
type ClaimFolder = dyn Fn(&Path) -> Result<(), String> + Send + Sync;

/// Where a song with no folder is kept, as the app says: its name (none
/// known: none) to the folder it takes, and told once it's there.
pub struct UntitledHome {
    /// The new folder for a song called this.
    pub folder: Box<ChooseFolder>,
    /// Claims that folder for this Studio, before a song that stays open is
    /// saved in it; or why it can't be.
    pub claim: Box<ClaimFolder>,
    /// The song has been saved in it.
    pub saved: Box<dyn Fn(&Path) + Send + Sync>,
}

impl std::fmt::Debug for UntitledHome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UntitledHome")
    }
}

use session_link::door::Beginning;

/// The song open here, as what the others send is held to it: only changes
/// to it are taken, whatever they say it's of.
pub(crate) struct SongOpen(pub(crate) SessionHistory);

impl session_link::door::Home for SongOpen {
    fn document(&self) -> Option<u64> {
        self.0.which().1
    }

    fn is_open(&self) -> bool {
        self.0.folder().is_some()
    }

    fn has(&self, document: u64, version: &sync::Version) -> Option<bool> {
        self.0.has_of(document, version)
    }

    fn begins(&self, document: u64, update: &sync::Update) -> Beginning {
        let begins = self.0.begins_in(document, update).unwrap_or_default();
        Beginning {
            authors: begins.authors,
            much: begins.much,
        }
    }

    fn is_new(&self, document: u64) -> bool {
        self.0.is_new(document)
    }

    fn lets_in(&self, document: u64, authors: &[u64]) {
        self.0.lets_in(document, authors);
    }

    fn author(&self) -> u64 {
        self.0.author()
    }
}

/// How what's said of a copy that was refused begins.
pub const NOT_OF_THE_SONG: &str = "What was on this device didn't belong to the song on the other computer";

/// The same of a window at home that was sent another song.
pub const NOT_IN_THE_SONG: &str = "What was just done in this window isn't in the song: another song's changes had come into it";

/// How it's said that something done here may not be in the song of the
/// session joined: the line was down, and it was opened anew there.
pub const NOT_THERE_IN_TIME: &str = "What was done here last may not have got into the song on the other computer";

/// How it's said that something came for a song too late to be told from
/// another song's.
pub const CAME_LATE: &str = "Something done in another window or on another device came after its song was left, and isn't in it";

/// How long after it couldn't be kept that's tried again.
const KEPT_AGAIN: Duration = Duration::from_secs(5);

/// How often what's done meanwhile is added to what's kept beside.
const TRIES: u32 = 20;

/// The same of a song opened with another mixed into it.
pub const ANOTHER_SONG_IN_IT: &str = session_history::ANOTHER_SONG_IN_IT;

/// What a copy that was refused is called where it's kept.
const KEPT_BESIDE: &str = "Not taken in";

/// A new folder for a name.
type NewFolder = Box<dyn Fn(&str) -> PathBuf + Send>;

/// What leaving a song needs to know.
#[derive(Default)]
pub(crate) struct Leaving {
    /// The document (its id) as a song with no folder was opened or made:
    /// edited since, it's worth keeping. Somebody else's session joined
    /// since is another document, and theirs to keep.
    opened_as: Mutex<Option<(u64, sync::Version)>>,
    /// Where such a song is kept; none, and it isn't (a command that opens
    /// one to look at it).
    home: Mutex<Option<UntitledHome>>,
    /// Where what a session's computer refused is kept without it.
    beside: Mutex<Option<NewFolder>>,
    /// What was, and in which folder.
    kept_beside: Mutex<Vec<KeptBeside>>,
    /// When that couldn't be, last: whoever asks twice a second waits.
    not_kept: Mutex<Option<Instant>>,
    /// Held while one is saved: asked for twice at once, it's saved once.
    saving: Mutex<()>,
    /// The folder the last such song was given here.
    kept_in: Mutex<Option<PathBuf>>,
    /// In a session joined, whether its others are there.
    joined: Mutex<Option<Others>>,
    /// Asks whoever hosts the song joined to save it.
    host_saves: Mutex<Option<HostSaves>>,
    told: Told,
}

/// The host of a song joined, asked to save it: what it answers.
type HostSaves = Arc<dyn Fn() -> Result<Option<serde_json::Value>, actions::Refusal> + Send + Sync>;

/// What was kept once: the steps alone don't tell, for a window filled again
/// goes on counting its person's from the same place.
struct KeptBeside {
    contents: session_history::Contents,
    song: project::ProjectState,
    folder: PathBuf,
}

/// The others of a session joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Others {
    /// None yet: just connected.
    Awaited,
    There,
    /// They were, and now nobody is: what's done from here on is only here.
    Gone,
}

impl Leaving {
    pub(crate) fn telling(told: Told) -> Leaving {
        Leaving {
            told,
            ..Leaving::default()
        }
    }

    /// `copies` kept in one new folder, or in one each for those that don't
    /// go together (one without its first steps). None for nothing, nor for
    /// what was kept before: a copy may be sent the same other song again
    /// and again, until whoever sends it lets go of it.
    fn keep_beside(&self, copies: Vec<sync::Update>) -> Result<Vec<(SessionHistory, PathBuf)>, String> {
        use sync::SharedDocument as _;
        let mut before = self.kept_beside.lock().unwrap_or_else(PoisonError::into_inner);
        let mut left = copies;
        let mut kept = Vec::new();
        while !left.is_empty() {
            let held = SessionHistory::new(session_history::fresh_peer());
            let empty = held.version();
            let given = left.clone();
            held.receive(given.clone()).map_err(|why| why.to_string())?;
            left.retain(|copy| !held.lacks(copy).is_empty());
            if held.version() == empty {
                if left.is_empty() {
                    break;
                }
                return Err("it doesn't read".into());
            }
            let song = project::Project::state(&held);
            let taken = given.iter().filter(|copy| held.lacks(copy).is_empty());
            let is_in = |was: &KeptBeside| was.song == song && taken.clone().all(|copy| was.contents.lacks(&copy.0).is_empty());
            if before.iter().any(|was| was.folder.exists() && is_in(was)) {
                continue;
            }
            let folder = self.place_beside()?;
            let save = project_file::ProjectFileAction::SaveSession {
                to: Some(folder.display().to_string()),
            };
            let when = project_file::When(now_seconds());
            project_file::ProjectFiles::run(&held, save, when).map_err(|why| {
                // Nothing in it, or it stays: the next try has another name.
                let _: Result<(), _> = std::fs::remove_dir(&folder);
                why.to_string()
            })?;
            if let Some(home) = &*self.home.lock().unwrap_or_else(PoisonError::into_inner) {
                (home.saved)(&folder);
            }
            before.push(KeptBeside {
                contents: held.contents(),
                song,
                folder: folder.clone(),
            });
            kept.push((held, folder));
        }
        Ok(kept)
    }

    /// A new folder for what a session's computer refused.
    fn place_beside(&self) -> Result<PathBuf, String> {
        if let Some(home) = &*self.home.lock().unwrap_or_else(PoisonError::into_inner) {
            return Ok((home.folder)(Some(KEPT_BESIDE)));
        }
        let beside = self.beside.lock().unwrap_or_else(PoisonError::into_inner);
        beside
            .as_ref()
            .map(|new| new(KEPT_BESIDE))
            .ok_or_else(|| "there's nowhere to keep it".into())
    }

    /// The song open goes for somebody else's, or as they opened it anew, and
    /// may have what never got there: kept, and said. True once it is; when it
    /// can't be, it's tried again a while later.
    pub(crate) fn lets_go(&self, session: &SessionHistory) -> bool {
        use sync::SharedDocument as _;
        let mut not_kept = self.not_kept.lock().unwrap_or_else(PoisonError::into_inner);
        if not_kept.is_some_and(|at| at.elapsed() < KEPT_AGAIN) {
            return false;
        }
        let kept = match session.folder() {
            Some(folder) => Ok(vec![folder]),
            None => {
                let all = session.updates_since(sync::Version::NOTHING).ok().flatten();
                let kept = self.keep_beside(all.into_iter().collect());
                kept.map(|kept| kept.into_iter().map(|(_, folder)| folder).collect())
            }
        };
        match kept {
            Ok(folders) => {
                for folder in folders {
                    tracing::warn!(folder = %folder.display(), "what was done last may not be in the session's song: kept");
                    self.told.tell(format!("{NOT_THERE_IN_TIME}. It's kept in {}.", folder.display()));
                }
                *not_kept = None;
                true
            }
            Err(why) => {
                tracing::error!(%why, "what was done last isn't in the session's song, and couldn't be kept");
                self.told.tell(format!(
                    "{NOT_THERE_IN_TIME}. It couldn't be kept here either: {why}. Save it somewhere."
                ));
                *not_kept = Some(Instant::now());
                false
            }
        }
    }
}

/// Said to the window, in turn ([`Engine::take_told`]).
#[derive(Clone, Default)]
pub(crate) struct Told(Arc<Mutex<std::collections::VecDeque<String>>>);

impl Told {
    pub(crate) fn tell(&self, what: String) {
        let mut told = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if told.contains(&what) {
            return;
        }
        if told.len() == TOLD_AT_MOST {
            told.pop_front();
        }
        told.push_back(what);
    }
}

/// Something came for a song just left and wasn't taken into it: its person
/// doesn't see it there, and is told.
pub(crate) struct CameLate {
    pub(crate) session: SessionHistory,
    pub(crate) told: Told,
    /// Each song's once: whoever sends it may do so again and again.
    pub(crate) said_of: Mutex<std::collections::BTreeSet<u64>>,
}

impl CameLate {
    pub(crate) fn wasnt_taken(&self, document: u64) {
        let Some(folder) = self.session.left_in(document) else { return };
        if self.said_of.lock().unwrap_or_else(PoisonError::into_inner).insert(document) {
            self.told.tell(format!("{CAME_LATE}: {}. Look it over.", folder.display()));
        }
    }
}

/// The most said and not yet shown: with nobody to show it, the oldest go.
const TOLD_AT_MOST: usize = 16;

/// The song open is only in memory, was edited, and couldn't be saved in a
/// folder of its own: it isn't left, as its edits would be gone.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "the song open was edited and has no folder, and couldn't be saved in {folder}: {why}. Save it somewhere else, or undo its edits, first"
)]
pub struct Unkept {
    pub folder: String,
    pub why: String,
}

/// Whose windows' changes are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Windows {
    /// Every plug-in's whose window is open is asked for its state.
    All,
    /// Those that said they changed: nothing is asked of the others, which
    /// may take long to answer.
    Changed,
}

impl Engine {
    /// From now on a song with no folder of its own (a REAPER project
    /// imported) is kept in one once it's edited: at the latest as it's left
    /// or the app ends, sooner by [`keep_untitled`](Self::keep_untitled).
    pub fn keep_untitled_in(&self, home: UntitledHome) {
        *self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner) = Some(home);
    }

    /// The song open has no folder of its own as it opens: `from` is the
    /// project file it was imported from, if it was.
    pub(crate) fn opened_untitled(&self, from: Option<&Path>) {
        use sync::SharedDocument as _;
        *self.imported_from.lock().unwrap_or_else(PoisonError::into_inner) = from.map(Path::to_path_buf);
        *self.leaving.opened_as.lock().unwrap_or_else(PoisonError::into_inner) = Some((self.session.document(), self.session.version()));
    }

    /// What's open is somebody else's session, not a song only in memory
    /// here.
    pub(crate) fn is_theirs(&self) {
        *self.leaving.opened_as.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn opened_as(&self) -> Option<(u64, sync::Version)> {
        self.leaving.opened_as.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// `fill` puts another song in the document open, which was left: no
    /// edit of the one before, however long it takes. As it was if refused.
    pub(crate) fn filled_by<T, E>(&self, fill: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let before = self.leaving.opened_as.lock().unwrap_or_else(PoisonError::into_inner).take();
        fill().inspect_err(|_| *self.leaving.opened_as.lock().unwrap_or_else(PoisonError::into_inner) = before)
    }

    /// Share this session, join another or leave it. A song only in memory
    /// is kept before theirs comes in; what's left of theirs once out of it
    /// is only a copy, worth keeping if it's edited from then on.
    pub(crate) fn connect(&self, act: &carrier::ConnectionAction) -> Result<(), carrier::CarrierError> {
        use carrier::ConnectionAction;
        if matches!(act, ConnectionAction::Connect { .. }) {
            self.keep_if_untitled()
                .map_err(|why| carrier::CarrierError::Unreachable { why: why.to_string() })?;
        }
        self.session_service.connect(act.clone())?;
        let joined = match act {
            ConnectionAction::Connect { .. } => {
                self.a_copy_of_theirs(false);
                Some(Others::Awaited)
            }
            ConnectionAction::Disconnect => {
                self.left_with_a_copy();
                None
            }
            ConnectionAction::Share => {
                self.session.is_shared();
                None
            }
        };
        *self.leaving.joined.lock().unwrap_or_else(PoisonError::into_inner) = joined;
        Ok(())
    }

    /// What's open goes for theirs as they open another song: a copy of
    /// theirs, `again` or still; and one of ours only where songs are kept,
    /// for it was kept first.
    fn a_copy_of_theirs(&self, again: bool) {
        self.is_theirs();
        let keeps = self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner).is_some();
        self.session.joins(keeps || again);
    }

    /// Out of their session, or left alone in it: what's open is ours now,
    /// worth keeping once it's edited here.
    fn left_with_a_copy(&self) {
        self.session.is_ours();
        if self.session.folder().is_none() && self.opened_as().is_none() {
            self.opened_untitled(None);
        }
    }

    /// In a session joined, the others going and coming back: with nobody
    /// there, an edit is only here, and kept as one's own song would be; as
    /// they're back, it's kept before theirs takes its place.
    pub(crate) fn others_watched(&self) {
        let now = *self.leaving.joined.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(before) = now else { return };
        let Some(others) = self.session_host.others() else { return };
        let there = others > 0;
        let now = match (before, there) {
            (Others::Awaited | Others::Gone, true) => {
                if let Err(why) = self.keep_if_untitled() {
                    // Tried again: until then it's ours, and theirs doesn't
                    // take its place.
                    tracing::debug!(%why, "what was done alone isn't kept yet");
                    return;
                }
                // What was done alone is kept as it's let go of.
                self.a_copy_of_theirs(before == Others::Gone);
                Others::There
            }
            (Others::There, false) => {
                tracing::info!("the others in the session are gone: what's done now is kept here");
                self.left_with_a_copy();
                Others::Gone
            }
            (Others::Awaited | Others::Gone, false) | (Others::There, true) => return,
        };
        let mut joined = self.leaving.joined.lock().unwrap_or_else(PoisonError::into_inner);
        // Unless it was left meanwhile.
        if *joined == Some(before) {
            *joined = Some(now);
        }
    }

    /// The way in for devices elsewhere: their carriers into this session go
    /// through it, and nothing of another song gets past it.
    #[must_use]
    pub fn door(&self) -> session_link::door::Door {
        session_link::door::Door::new(Arc::new(SongOpen(self.session.clone())))
    }

    /// Whether the computer whose session this is refuses our copy of its
    /// song: it holds something that isn't of it.
    #[must_use]
    pub fn is_refused_there(&self) -> bool {
        self.session_host.is_refused()
    }

    /// What was refused there kept in a folder of its own, with what the
    /// `windows` here have, each by its author, and the song asked for
    /// afresh. Nothing is let go of until it's kept.
    ///
    /// # Errors
    ///
    /// Why it isn't kept: it's still what's open.
    pub fn begin_again(&self, windows: impl FnOnce() -> Vec<(u64, sync::Update)>) -> Result<(), String> {
        use sync::SharedDocument as _;
        if !self.session.is_a_copy() {
            if self.is_refused_there() {
                // Saved here since: it stays where it is, and who shares the
                // session leads us from it to their song.
                if let Some(folder) = self.session.folder() {
                    self.tell(format!(
                        "{NOT_OF_THE_SONG}, so it wasn't put into it. It stays in {}. The song is fetched again.",
                        folder.display()
                    ));
                }
                self.session_host.starts_afresh();
            } else {
                // Ours, and only windows here were sent another: they take
                // the song from us again.
                self.session.seen_afresh();
            }
            return Ok(());
        }
        let mut kept = self.session.version();
        let ours = self.session.updates_since(sync::Version::NOTHING).ok().flatten();
        let mut copies = self
            .leaving
            .keep_beside(windows().into_iter().map(|(_, all)| all).chain(ours).collect())?;
        // What was done here meanwhile is kept as well.
        let mut tries = 0;
        while !self.session.begin_again(&kept) {
            let now = self.session.version();
            if tries >= TRIES {
                return Err("it's still being changed".into());
            }
            let since = if copies.is_empty() { sync::Version::NOTHING } else { kept };
            let newer = self.session.updates_since(since).ok().flatten();
            if copies.is_empty() {
                // All of it was kept before; this may not be.
                copies = self.leaving.keep_beside(newer.into_iter().collect())?;
            } else if let (Some(newer), Some((held, _))) = (newer, copies.last()) {
                held.receive(vec![newer.clone()]).map_err(|why| why.to_string())?;
                if !held.lacks(&newer).is_empty() {
                    return Err("the last changes don't go with the rest".into());
                }
                held.save().map_err(|why| why.to_string())?;
            }
            (kept, tries) = (now, tries + 1);
        }
        for (_, folder) in &copies {
            tracing::warn!(folder = %folder.display(), "the session's computer refused what was here: kept, and the song is asked for again");
            self.tell(format!(
                "{NOT_OF_THE_SONG}, so it wasn't put into it. It's kept in {}. The song is fetched again.",
                folder.display()
            ));
        }
        self.is_theirs();
        self.session_host.starts_afresh();
        Ok(())
    }

    /// Whether the session joined is at another song, and the one here stays
    /// for it was never saved, or is recorded into.
    #[must_use]
    pub fn stays_behind(&self) -> bool {
        self.session_host.stays_behind()
    }

    /// Whether the session is somebody else's, there or not just now.
    #[must_use]
    pub fn has_joined(&self) -> bool {
        self.leaving.joined.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    /// What was done in `windows` here, each with its author, and may never
    /// have got into the song of the session joined: kept, with what it was
    /// done to, and said.
    ///
    /// # Errors
    ///
    /// Why it isn't kept.
    pub fn keep_lost(&self, windows: Vec<(u64, sync::Update)>) -> Result<(), String> {
        for (_, folder) in self.leaving.keep_beside(windows.into_iter().map(|(_, all)| all).collect())? {
            self.tell(format!("{NOT_THERE_IN_TIME}. It's kept in {}.", folder.display()));
        }
        Ok(())
    }

    /// Whether the song open is a copy of somebody else's.
    #[must_use]
    pub fn is_a_copy(&self) -> bool {
        self.session.is_a_copy()
    }

    /// Whether the song open has all that a window here, at `version`, had of
    /// its person's doing.
    #[must_use]
    pub fn has_all_by(&self, author: u64, version: &sync::Version) -> bool {
        self.session.has_all_by(author, version)
    }

    /// Before `windows` here, each with its author, take our song again: what
    /// its person did that never got here is kept beside, with what it was
    /// done to.
    ///
    /// # Errors
    ///
    /// Why it isn't kept.
    pub fn keep_undone(&self, windows: Vec<(u64, sync::Update)>) -> Result<(), String> {
        let undone = windows
            .into_iter()
            .filter(|(author, all)| self.session.lacks(all).contains(author))
            .map(|(_, all)| all);
        for (_, folder) in self.leaving.keep_beside(undone.collect())? {
            self.tell(format!("{NOT_IN_THE_SONG}. It's kept in {}.", folder.display()));
        }
        Ok(())
    }

    /// Where what a session's computer refused is kept by an app that keeps
    /// no other songs: a second window on somebody's session. `new` gives a
    /// new folder for a name.
    pub fn keep_refused_in(&self, new: impl Fn(&str) -> PathBuf + Send + 'static) {
        *self.leaving.beside.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(new));
    }

    /// How a second window on a song has it saved: its folder is the first
    /// one's, which is asked by `host`.
    pub fn saved_by_its_host(&self, host: impl Fn() -> Result<Option<serde_json::Value>, actions::Refusal> + Send + Sync + 'static) {
        *self.leaving.host_saves.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(host));
    }

    /// Who saves the song open, when that's its host; none: this one does.
    fn host_saves(&self) -> Option<HostSaves> {
        let joined = matches!(self.session_service.status().connection, carrier::Connection::Joined { .. });
        let host = self.leaving.host_saves.lock().unwrap_or_else(PoisonError::into_inner);
        host.clone().filter(|_| joined && self.session.folder().is_none())
    }

    /// Whether saving the song open is asked of another window's Session,
    /// which takes as long as it takes.
    pub fn is_saved_by_its_host(&self) -> bool {
        self.host_saves().is_some()
    }

    /// `file`, when it saves a song that's its host's to save.
    pub(crate) fn save_by_its_host(
        &self,
        file: &project_file::ProjectFileAction,
    ) -> Option<Result<Option<serde_json::Value>, actions::Refusal>> {
        let save = matches!(file, project_file::ProjectFileAction::SaveSession { to: None });
        self.host_saves().filter(|_| save).map(|host| host())
    }

    /// Whether everybody else in the session joined is gone.
    fn is_alone(&self) -> bool {
        *self.leaving.joined.lock().unwrap_or_else(PoisonError::into_inner) == Some(Others::Gone)
    }

    /// Which document is open: what [`keep_untitled_of`](Self::keep_untitled_of)
    /// is asked to keep.
    pub fn document(&self) -> u64 {
        self.session.document()
    }

    /// Whether what's open is somebody's song: kept in a folder, imported
    /// from a file, or the session joined's (or left with a copy of it). An
    /// app that makes a show of its own (Ignition's Realtime) makes it only
    /// where there's none: in the document the engine started with. Never
    /// waits on whoever is changing the song.
    pub fn has_a_song(&self) -> bool {
        self.session.folder().is_some()
            || self.opened_as().is_some()
            || self.leaving.joined.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }

    /// Whether the song open could be given a folder of its own: it has
    /// none, there's somewhere to keep it, and it's this Studio's, not that
    /// of a session joined whose others are there.
    fn has_no_folder(&self) -> bool {
        self.session.folder().is_none()
            && self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner).is_some()
            && (self.is_alone() || !matches!(self.session_service.status().connection, carrier::Connection::Joined { .. }))
    }

    /// Whether the song open is only in memory: it has no folder, and it
    /// was edited since it was opened. Asked a few times a second.
    pub fn is_unkept(&self) -> bool {
        use sync::SharedDocument as _;
        if !self.has_no_folder() {
            return false;
        }
        self.opened_as()
            .is_some_and(|(document, version)| self.session.document() == document && self.session.version() != version)
    }

    /// The folder a song only in memory would be kept in; none with nothing
    /// to keep ([`is_unkept`](Self::is_unkept)), and none while it's
    /// recorded into: its media would be looked for in the new folder, not
    /// where its takes are being written.
    pub fn untitled_home(&self) -> Option<PathBuf> {
        if self.recorder.state().recording() || !self.is_unkept() {
            return None;
        }
        self.home_folder()
    }

    /// The folder the song open would be given, by its name.
    fn home_folder(&self) -> Option<PathBuf> {
        let name = self
            .imported_from()
            .and_then(|from| from.file_stem().map(|stem| stem.to_string_lossy().into_owned()));
        let home = self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner);
        home.as_ref().map(|home| (home.folder)(name.as_deref()))
    }

    /// Save the song that's only in memory in `folder`, where it's kept from
    /// then on. The folder it has, if it was given one meanwhile. Its media
    /// is played from where it is.
    ///
    /// # Errors
    ///
    /// Why it couldn't be saved.
    pub fn keep_untitled(&self, folder: &Path) -> Result<PathBuf, actions::Refusal> {
        let _one = self.leaving.saving.lock().unwrap_or_else(PoisonError::into_inner);
        self.keep_in(folder)
    }

    /// [`keep_untitled`](Self::keep_untitled) for `document`, asked for a
    /// while ago: nothing, and `None`, when another song is open by now
    /// (the one left was kept as it was).
    ///
    /// # Errors
    ///
    /// Why it couldn't be saved.
    pub fn keep_untitled_of(&self, document: u64, folder: &Path) -> Result<Option<PathBuf>, actions::Refusal> {
        let _one = self.leaving.saving.lock().unwrap_or_else(PoisonError::into_inner);
        if self.session.document() != document {
            return Ok(None);
        }
        self.keep_in(folder).map(Some)
    }

    /// The work of both, one at a time.
    fn keep_in(&self, folder: &Path) -> Result<PathBuf, actions::Refusal> {
        if let Some(has) = self.session.folder() {
            return Ok(has);
        }
        let history = folder.join(session_history::HISTORY);
        let had_history = history.exists();
        let saved = self.run(actions::Request {
            by: session::Author::LOCAL,
            action: project_file::ProjectFileAction::SaveSession {
                to: Some(folder.display().to_string()),
            }
            .into(),
        });
        let Some(folder) = self.session.folder() else {
            // Still only in memory. The history it began there goes, so the
            // next try isn't refused as over a song.
            if !had_history
                && history.exists()
                && let Err(why) = std::fs::remove_file(&history)
            {
                tracing::warn!(%why, file = %history.display(), "a history begun and not finished stays");
            }
            return saved.map(|_| folder.to_path_buf());
        };
        // In its folder from here on, its text saved or not: its edits are
        // in the history there, and what's recorded next is named from it.
        self.media_in(&folder);
        *self.leaving.kept_in.lock().unwrap_or_else(PoisonError::into_inner) = Some(folder.clone());
        if let Some(home) = &*self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner) {
            (home.saved)(&folder);
        }
        tracing::info!(folder = %folder.display(), "a song with no folder was edited: kept in one of its own");
        saved.map(|_| folder)
    }

    /// Whether the song open is one that had no folder and was given its own
    /// here, not by whoever opened it.
    pub(crate) fn is_kept_here(&self) -> bool {
        let kept_in = self.leaving.kept_in.lock().unwrap_or_else(PoisonError::into_inner).clone();
        kept_in.is_some() && kept_in == self.session.folder()
    }

    /// Give even an unedited import its own folder before copying files.
    /// The first save rebases all existing links to the original project.
    pub fn home_for_media(&self, document: u64) -> Result<PathBuf, String> {
        let _one = self.leaving.saving.lock().unwrap_or_else(PoisonError::into_inner);
        if self.document() != document {
            return Err("Song changed during import".into());
        }
        if let Some(folder) = self.session.folder() {
            return Ok(folder);
        }
        if !self.has_no_folder() || self.recorder.state().recording() {
            return Err("Save the song before inserting media".into());
        }
        let folder = self.home_folder().ok_or("Save the song before inserting media")?;
        if let Some(home) = &*self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner) {
            (home.claim)(&folder)?;
        }
        self.keep_in(&folder).map_err(|why| why.to_string())
    }

    /// A song with no folder is given one before it's recorded into, edited
    /// or not: its takes and the log of them are then in it from the first
    /// block, and found again if the app ends. One that can't be is recorded
    /// into all the same.
    pub(crate) fn home_before_recording(&self) {
        // One being given its folder now has it as it's recorded into.
        drop(self.leaving.saving.lock().unwrap_or_else(PoisonError::into_inner));
        // With nothing armed it's refused, and nothing is recorded.
        if !self.has_no_folder() || !self.project.state().mixer.strips().any(|(_, strip)| strip.records()) {
            return;
        }
        let Some(folder) = self.home_folder() else { return };
        let claimed = match &*self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(home) => (home.claim)(&folder),
            None => Ok(()),
        };
        let kept = claimed.and_then(|()| self.keep_untitled(&folder).map(drop).map_err(|why| why.to_string()));
        if let Err(why) = kept {
            tracing::error!(%why, folder = %folder.display(), "recording into a song with no folder of its own");
            self.tell(format!(
                "This song couldn't be saved in {} before recording: {why}. The recording is only safe once it's saved.",
                folder.display()
            ));
        }
    }

    /// This song is left for another: its recording stopped and in it, what
    /// plug-ins' windows did kept, and a folder of its own if it's only in
    /// memory.
    ///
    /// # Errors
    ///
    /// It couldn't be given one: it isn't to be left.
    pub(crate) fn leave_song(&self) -> Result<(), Unkept> {
        self.stop_before_leaving();
        self.end_rides();
        self.keep_windows_changes(Windows::All);
        self.keep_if_untitled()
    }

    /// [`leave_song`](Self::leave_song) for a setlist's song, a recording
    /// going on: that song may be a part of what's recorded. Into a song
    /// with no folder it can't go on: stopped, and then it's given one.
    /// While playing no plug-in's window is waited for that said nothing.
    /// The rides end as the next song is loaded: it may be this one still.
    pub(crate) fn leave_for_set(&self) -> Result<(), Unkept> {
        use transport::Transport as _;
        if self.session.folder().is_none() {
            self.stop_before_leaving();
            self.end_rides();
        }
        self.settle_before_leaving();
        self.keep_windows_changes(if self.transport.sent().playing {
            Windows::Changed
        } else {
            Windows::All
        });
        self.keep_if_untitled()
    }

    fn keep_if_untitled(&self) -> Result<(), Unkept> {
        let Some(folder) = self.untitled_home() else { return Ok(()) };
        self.keep_untitled(&folder).map(drop).map_err(|why| {
            tracing::error!(%why, folder = %folder.display(), "an edited song with no folder couldn't be kept");
            Unkept {
                folder: folder.display().to_string(),
                why: why.to_string(),
            }
        })
    }

    /// What was done in a plug-in's window still open, or not yet kept, kept
    /// in the document.
    pub(crate) fn keep_windows_changes(&self, of: Windows) {
        let open = match of {
            Windows::All => self.writing.blocks_with_open_editors(&self.mix),
            Windows::Changed => Vec::new(),
        };
        self.writing.keep_changes(&self.session, &self.project, &self.mix, open);
    }

    /// The app is ending: what the others in the session sent is taken in,
    /// what's open is left as for another song, and every song edited here
    /// is whole on disk as this returns. The files are written before the
    /// plug-ins are asked, as one may never answer.
    pub fn finish(&self) {
        self.session_host.receive(now_seconds() as f64 * 1_000.0);
        self.stop_before_leaving();
        self.end_rides();
        self.finish_files();
        self.keep_windows_changes(Windows::All);
        self.finish_files();
    }

    fn finish_files(&self) {
        // Said in the log; there's nobody left to refuse.
        let _ = self.keep_if_untitled();
        self.session.finish();
    }

    /// How long the current song has been waiting for history storage.
    pub fn saving_for(&self) -> Option<std::time::Duration> {
        self.session.saving_for()
    }

    /// Why this song's edits aren't being written to disk; none when they
    /// are. `Pending` while the session is being changed (ask again): this
    /// never waits.
    pub fn unwritten(&self) -> std::task::Poll<Option<String>> {
        self.session.trouble()
    }

    /// Something that happened by itself, for the window to say. Said once
    /// however often it's told before it's shown.
    pub fn tell(&self, what: String) {
        self.leaving.told.tell(what);
    }

    /// What happened by itself (a recording stopped as its disk filled) and
    /// hasn't been said, the oldest first; each once.
    pub fn take_told(&self) -> Option<String> {
        self.session
            .take_recovery()
            .or_else(|| {
                self.writing
                    .missing_states
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .pop_first()
                    .map(|(_, message)| message)
            })
            .or_else(|| self.leaving.told.0.lock().unwrap_or_else(PoisonError::into_inner).pop_front())
    }
}
