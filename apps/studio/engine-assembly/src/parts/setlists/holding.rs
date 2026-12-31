//! The songs of the set held ready ahead, inside a budget of memory: which
//! ones is `set_playback::held`'s rule; here each is worked out, made ready
//! and let go, one step at a time on a thread of its own ([`Holder::work`]).

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use set_performance::{HeldSong, Holding, NoRoom};
use set_playback::{Prepared, held};

use super::*;

/// The budget on a machine that doesn't say how much memory it has.
const BUDGET: u64 = 2 << 30;
/// How often the thread looks whether the song left still sounds, before
/// it lets go of anything.
const LOOK: Duration = Duration::from_millis(10);

/// How far the setlist open is made ready (every song's media that's
/// loaded whole loaded, so going to a song reads nothing from disk but
/// where it's streamed from).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Readiness {
    /// The setlist's songs that are here, and those held ready.
    pub songs: usize,
    pub ready: usize,
    /// Of those held: files loaded whole, and files left to stream while
    /// they play.
    pub loaded: usize,
    pub streamed: usize,
    /// Nothing is left to do: every song that fits the budget is ready.
    pub done: bool,
}

/// One song's session (a show's parts are one).
struct Kept {
    folder: PathBuf,
    /// The folder as the disk names it.
    key: PathBuf,
    /// Its recordings, once worked out, and the memory they take.
    files: Vec<media::MediaId>,
    bytes: Option<u64>,
    /// Of that, the files loaded whole.
    whole: u64,
    prepared: Prepared,
    /// Asked for, or let go, by name.
    asked: Option<bool>,
    loaded: usize,
    streamed: usize,
    /// Its tuned takes not listened to yet.
    to_hear: bool,
}

impl Kept {
    fn new(folder: &Path) -> Kept {
        Kept {
            folder: folder.to_path_buf(),
            key: Cooking::key(folder),
            files: Vec::new(),
            bytes: None,
            whole: 0,
            prepared: Prepared::Waiting,
            asked: None,
            loaded: 0,
            streamed: 0,
            to_hear: false,
        }
    }

    fn is_failed(&self) -> bool {
        matches!(self.prepared, Prepared::Failed { .. })
    }

    fn is_ready(&self) -> bool {
        matches!(self.prepared, Prepared::Ready { .. })
    }
}

/// The set's songs, and where it stands.
#[derive(Default)]
struct Songs {
    /// The budget asked for; none is half this machine's memory.
    budget: Option<u64>,
    songs: Vec<Kept>,
    /// The song it stands on, then those after it (by key).
    coming: Vec<PathBuf>,
    /// A thread is at it.
    working: bool,
}

/// What's to do next.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// Work out what it takes.
    Size(PathBuf),
    Prepare(PathBuf),
    Release(PathBuf),
    /// Listen to its tuned takes: last, as one never listened to before
    /// takes seconds, and every song plays without waiting for it.
    Hear(PathBuf),
    Done,
}

impl Songs {
    fn budget(&self) -> u64 {
        self.budget
            .unwrap_or_else(|| sample_stream::budget::machine_memory().map_or(BUDGET, |all| all / 2))
    }

    fn at(&self, key: &Path) -> Option<usize> {
        self.songs.iter().position(|song| song.key == key)
    }

    fn get(&mut self, key: &Path) -> Option<&mut Kept> {
        self.songs.iter_mut().find(|song| song.key == key)
    }

    /// The songs in the order the set comes to them, the one it stands on
    /// first (none when it isn't one of them), and what each needs.
    fn in_order(&self) -> (Vec<Option<usize>>, Vec<held::Need>) {
        let mut order = vec![self.coming.first().and_then(|key| self.at(key))];
        for at in self.coming.iter().skip(1).filter_map(|key| self.at(key)) {
            if !order.contains(&Some(at)) {
                order.push(Some(at));
            }
        }
        let ahead = order.len();
        order.extend((0..self.songs.len()).map(Some).filter(|at| !order.contains(at)).collect::<Vec<_>>());
        let needs = order
            .iter()
            .enumerate()
            .map(|(place, at)| match at.map(|at| &self.songs[at]) {
                Some(song) => held::Need {
                    bytes: song.bytes,
                    // One that can't be made ready takes no one's place.
                    asked: if song.is_failed() { Some(false) } else { song.asked },
                    behind: place >= ahead,
                },
                None => held::Need {
                    bytes: Some(0),
                    ..held::Need::default()
                },
            })
            .collect();
        (order, needs)
    }

    /// What's to do next: a song no longer held let go before another is
    /// made ready, so what's held stays inside the budget; the songs next
    /// in line made ready before those after them are worked out.
    fn next(&mut self) -> Step {
        let (order, needs) = self.in_order();
        let holds = held::held_ready(&needs, self.budget());
        let sized = needs.iter().all(|need| need.bytes.is_some() || need.asked == Some(false));
        let places: Vec<(usize, bool)> = order.iter().zip(holds).filter_map(|(at, held)| Some(((*at)?, held))).collect();
        for (at, _) in places.iter().filter(|(_, held)| !held) {
            let song = &mut self.songs[*at];
            if song.prepared.is_held() && (sized || song.asked == Some(false)) {
                return Step::Release(song.key.clone());
            }
            if sized && song.prepared == Prepared::Waiting {
                song.prepared = Prepared::OverBudget;
            }
        }
        for (at, held) in &places {
            let song = &self.songs[*at];
            if song.is_failed() || song.asked == Some(false) && !held {
                continue;
            }
            if song.bytes.is_none() {
                return Step::Size(song.key.clone());
            }
            if *held && !song.is_ready() {
                return Step::Prepare(song.key.clone());
            }
        }
        match places
            .iter()
            .map(|(at, _)| &self.songs[*at])
            .find(|song| song.is_ready() && song.to_hear)
        {
            Some(song) => Step::Hear(song.key.clone()),
            None => Step::Done,
        }
    }

    fn used(&self) -> u64 {
        self.songs
            .iter()
            .filter(|song| song.prepared.is_held())
            .filter_map(|song| song.bytes)
            .sum()
    }
}

/// Holds the set's songs ready: what it takes to.
pub(crate) struct Holder {
    pub(crate) session: SessionHistory,
    pub(crate) media: Arc<Traced<media_store::FileStore>>,
    pub(crate) tuner: vocal_tuning::TunerRef,
    pub(crate) lighting: Cooking,
    pub(crate) mix: Arc<Mutex<Mix>>,
    pub(crate) transport: TransportRef,
    pub(crate) pages: Arc<crate::parts::free_pages::FreePages>,
    songs: Mutex<Songs>,
    /// Which opening of a set it's for: a later one stops it.
    opening: AtomicU64,
    /// The frame the song before has gone by, as last landed.
    gone_by: AtomicU64,
}

impl Holder {
    pub(crate) fn new(
        session: SessionHistory,
        media: Arc<Traced<media_store::FileStore>>,
        tuner: vocal_tuning::TunerRef,
        lighting: Cooking,
        mix: Arc<Mutex<Mix>>,
        transport: TransportRef,
        pages: Arc<crate::parts::free_pages::FreePages>,
    ) -> Holder {
        Holder {
            session,
            media,
            tuner,
            lighting,
            mix,
            transport,
            pages,
            songs: Mutex::default(),
            opening: AtomicU64::new(0),
            gone_by: AtomicU64::new(0),
        }
    }

    fn songs(&self) -> MutexGuard<'_, Songs> {
        self.songs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How far it is.
    pub(crate) fn readiness(&self) -> Readiness {
        let songs = self.songs();
        let ready = || songs.songs.iter().filter(|song| song.is_ready());
        Readiness {
            songs: songs.songs.len(),
            ready: ready().count(),
            loaded: ready().map(|song| song.loaded).sum(),
            streamed: ready().map(|song| song.streamed).sum(),
            done: !songs.working && self.opening.load(Ordering::Acquire) > 0,
        }
    }

    pub(crate) fn holding(&self) -> Holding {
        let songs = self.songs();
        Holding {
            budget: songs.budget(),
            used: songs.used(),
            songs: songs
                .songs
                .iter()
                .map(|song| HeldSong {
                    folder: song.folder.clone(),
                    bytes: song.bytes,
                    prepared: match (&song.prepared, song.asked) {
                        // As good as gone: the thread is on its way.
                        (Prepared::Ready { .. } | Prepared::Loading, Some(false)) => Prepared::Released,
                        (prepared, _) => prepared.clone(),
                    },
                })
                .collect(),
        }
    }

    /// Whether the song in `folder` is one held.
    pub(crate) fn holds(&self, folder: &Path) -> bool {
        let key = Cooking::key(folder);
        let songs = self.songs();
        songs.at(&key).is_none_or(|at| songs.songs[at].prepared.is_held())
    }

    /// Whether it has no song at all (a build that makes none ready ahead).
    pub(crate) fn is_empty(&self) -> bool {
        self.songs().songs.is_empty()
    }

    /// Another setlist is open, its songs in `folders`: what was held of the
    /// one before let go. The same songs heard another way keep their files
    /// (they're heard the first way again at once), and what was asked of
    /// them by name.
    pub(crate) fn open(self: &Arc<Self>, folders: &[PathBuf]) {
        let opening = {
            let mut songs = self.songs();
            let opening = self.opening.fetch_add(1, Ordering::AcqRel) + 1;
            let mut fresh: Vec<Kept> = Vec::new();
            for folder in folders {
                let mut song = Kept::new(folder);
                if !fresh.iter().any(|kept| kept.key == song.key) {
                    song.asked = songs.at(&song.key).and_then(|at| songs.songs[at].asked);
                    fresh.push(song);
                }
            }
            let same = songs.songs.iter().map(|song| &song.key).eq(fresh.iter().map(|song| &song.key));
            if !same {
                fresh.iter_mut().for_each(|song| song.asked = None);
            }
            songs.songs = fresh;
            songs.working = true;
            self.session.forget_prepared();
            self.media.0.forget_prepared();
            if !same {
                self.media.0.another_setlist();
            }
            opening
        };
        self.lighting.forget();
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).forget_players();
        self.start(opening);
    }

    /// The set has `folders` too now.
    pub(crate) fn add(self: &Arc<Self>, folders: &[PathBuf]) {
        {
            let mut songs = self.songs();
            for folder in folders {
                let song = Kept::new(folder);
                if songs.at(&song.key).is_none() {
                    songs.songs.push(song);
                }
            }
        }
        self.go_on();
    }

    /// The set stands on the first of `coming`: held from here, whatever it
    /// was before.
    pub(crate) fn stands_at(self: &Arc<Self>, coming: &[PathBuf]) {
        let coming: Vec<PathBuf> = coming.iter().map(|folder| Cooking::key(folder)).collect();
        {
            let mut songs = self.songs();
            if let Some(song) = coming.first().and_then(|key| songs.get(key)) {
                if song.asked == Some(false) {
                    song.asked = None;
                }
                if !song.is_ready() {
                    // Open, so in memory: let go once the set has gone on.
                    song.prepared = Prepared::Loading;
                }
            }
            songs.coming = coming;
            if songs.songs.is_empty() {
                return;
            }
        }
        self.go_on();
    }

    /// The song before sounds until `frame`: nothing is let go before.
    pub(crate) fn sounds_until(&self, frame: u64) {
        self.gone_by.store(frame, Ordering::Release);
    }

    pub(crate) fn set_budget(self: &Arc<Self>, bytes: Option<u64>) {
        {
            let mut songs = self.songs();
            songs.budget = bytes;
            for song in &mut songs.songs {
                if song.prepared == Prepared::OverBudget {
                    song.prepared = Prepared::Waiting;
                }
            }
        }
        self.go_on();
    }

    /// Hold the song in `folder`, wherever the set stands.
    pub(crate) fn ask_for(self: &Arc<Self>, folder: &Path) -> Result<(), NoRoom> {
        let key = Cooking::key(folder);
        let known = {
            let songs = self.songs();
            songs.at(&key).is_some_and(|at| songs.songs[at].bytes.is_some())
        };
        let sized = (!known).then(|| self.size(&key, folder));
        {
            let mut songs = self.songs();
            let new = songs.at(&key).is_none();
            if new {
                songs.songs.push(Kept::new(folder));
            }
            if let (Some(sized), Some(song)) = (sized, songs.get(&key)) {
                sized.put_in(song);
            }
            // One that failed is tried again, needing what it did.
            let failed = songs.get(&key).filter(|song| song.is_failed()).map(|song| {
                std::mem::take(&mut song.prepared);
            });
            let (order, needs) = songs.in_order();
            let place = order.iter().position(|at| at.is_some() && *at == songs.at(&key)).unwrap_or(0);
            if let Err(set_playback::SetError::OverBudget { needs, has }) = held::may_prepare(&needs, place, songs.budget()) {
                if new {
                    songs.songs.pop();
                }
                return Err(NoRoom { needs, has });
            }
            if let Some(song) = songs.get(&key) {
                song.asked = Some(true);
                if failed.is_some() || !song.prepared.is_held() {
                    song.prepared = Prepared::Waiting;
                }
            }
        }
        self.go_on();
        Ok(())
    }

    /// Let go of the song in `folder` until it's asked for, or gone to.
    pub(crate) fn let_go(self: &Arc<Self>, folder: &Path) {
        let key = Cooking::key(folder);
        if let Some(song) = self.songs().get(&key) {
            song.asked = Some(false);
            if !song.prepared.is_held() {
                song.prepared = Prepared::Released;
            }
        }
        self.go_on();
    }

    /// Have a thread at it, if none is.
    fn go_on(self: &Arc<Self>) {
        let opening = {
            let mut songs = self.songs();
            if std::mem::replace(&mut songs.working, true) {
                return;
            }
            self.opening.load(Ordering::Acquire).max(1)
        };
        // Asked before any set was opened: this is its first.
        let _ = self.opening.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
        self.start(opening);
    }

    fn start(self: &Arc<Self>, opening: u64) {
        let holder = self.clone();
        let spawned = std::thread::Builder::new()
            .name("setlist ready".into())
            .spawn(move || holder.work(opening));
        if let Err(why) = spawned {
            self.songs().working = false;
            tracing::warn!(%why, "no thread to make the setlist ready: each song loads when it's gone to");
        }
    }

    /// Another setlist's by now: nothing more of `opening` goes anywhere.
    fn is_over(&self, opening: u64) -> bool {
        self.opening.load(Ordering::Acquire) != opening
    }

    /// One step after another, until nothing's left to do.
    fn work(&self, opening: u64) {
        loop {
            let step = {
                let mut songs = self.songs();
                if self.is_over(opening) {
                    return;
                }
                let step = songs.next();
                if step == Step::Done {
                    songs.working = false;
                    drop(songs);
                    if !self.is_over(opening) {
                        self.media.0.forget_before();
                        if opening > 1 {
                            self.pages.give_back();
                        }
                    }
                    return;
                }
                if let Step::Prepare(key) = &step
                    && let Some(song) = songs.get(key)
                {
                    song.prepared = Prepared::Loading;
                }
                step
            };
            match step {
                Step::Size(key) => {
                    let Some(folder) = self.folder_of(&key) else { continue };
                    let sized = self.size(&key, &folder);
                    let mut songs = self.songs();
                    if self.is_over(opening) {
                        return;
                    }
                    if let Some(song) = songs.get(&key) {
                        sized.put_in(song);
                    }
                }
                Step::Prepare(key) => {
                    let Some(folder) = self.folder_of(&key) else { continue };
                    self.make_ready(&key, &folder, opening);
                }
                Step::Release(key) => {
                    if self.may_still_sound() {
                        std::thread::sleep(LOOK);
                    } else {
                        self.release(&key, opening);
                    }
                }
                Step::Hear(key) => {
                    if let Some(folder) = self.folder_of(&key) {
                        self.hear(&key, &folder, opening);
                    }
                    if let Some(song) = self.songs().get(&key).filter(|_| !self.is_over(opening)) {
                        song.to_hear = false;
                    }
                }
                Step::Done => return,
            }
        }
    }

    /// The folder the set names the song at `key` by: its recordings are
    /// found from there.
    fn folder_of(&self, key: &Path) -> Option<PathBuf> {
        self.songs().get(key).map(|song| song.folder.clone())
    }

    /// Whether the song before the one open may sound yet.
    fn may_still_sound(&self) -> bool {
        use transport::Transport as _;
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.is_holding()
            || self.transport.sent().playing && self.transport.now() < self.gone_by.load(Ordering::Acquire)
    }

    /// What the song at `key` takes held: its recordings' headers read.
    fn size(&self, key: &Path, folder: &Path) -> Sized {
        let reference = self.mix.lock().unwrap_or_else(PoisonError::into_inner).hearing;
        let files = recordings(folder, reference);
        // What the others come to loaded whole, as the store counts it.
        let before = self
            .songs()
            .songs
            .iter()
            .filter(|song| song.key != key)
            .map(|song| song.whole)
            .sum();
        self.weigh(files, before)
    }

    fn weigh(&self, files: Vec<media::MediaId>, before: u64) -> Sized {
        let mut whole = before;
        let bytes = files.iter().filter_map(|file| self.media.0.takes(file, &mut whole)).sum();
        Sized {
            files,
            bytes,
            whole: whole - before,
        }
    }

    /// The song at `key` made ready: its session opened ahead
    /// (`SessionHistory::prepare`: going to it swaps it in), each audio
    /// item's media loaded whole when playing would load it (streamed media
    /// is left to stream), its lights and its players built.
    fn make_ready(&self, key: &Path, folder: &Path, opening: u64) {
        let opened = self.session.prepare(folder);
        // Its media before its players: they're told what to play once,
        // here, and not again as the song comes in, so a file still
        // loading then would leave its item silent.
        let reference = self.mix.lock().unwrap_or_else(PoisonError::into_inner).hearing;
        let files = recordings(folder, reference);
        let (mut loaded, mut streamed, mut missing) = (0, 0, 0);
        for file in &files {
            if self.is_over(opening) {
                return;
            }
            match self.media.0.prepare(file.clone()) {
                Ok(true) => loaded += 1,
                Ok(false) => streamed += 1,
                // Not here or unreadable: its item is silent when it plays.
                Err(_) => missing += 1,
            }
        }
        let mut to_hear = false;
        if let Some(project) = self.session.prepared_state(folder) {
            self.lighting.cook(folder, &project);
            let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            if self.is_over(opening) {
                return;
            }
            mix.check_items(&project);
            mix.prepare_players(key.to_path_buf(), folder, &project);
            to_hear = !reference.is_reference() && !tuned_takes(&project).is_empty();
        }
        // What it takes, now that it's in memory.
        let sized = self.weigh(files, 0);
        let mut songs = self.songs();
        if self.is_over(opening) {
            return;
        }
        let Some(song) = songs.get(key) else { return };
        song.prepared = match opened {
            Ok(()) => Prepared::Ready { missing },
            Err(why) => {
                tracing::warn!(folder = %folder.display(), %why, "a song couldn't be made ready: it opens when it's gone to");
                Prepared::Failed { why: why.to_string() }
            }
        };
        (song.loaded, song.streamed, song.to_hear) = (loaded, streamed, to_hear);
        sized.put_in(song);
    }

    /// The song at `key` let go of: its players, its lights, its session,
    /// and its recordings no other song held plays.
    fn release(&self, key: &Path, opening: u64) {
        let files = {
            let mut songs = self.songs();
            if self.is_over(opening) || songs.coming.first().is_some_and(|current| current == key) {
                return;
            }
            let others: std::collections::HashSet<media::MediaId> = songs
                .songs
                .iter()
                .filter(|song| song.key != key && song.prepared.is_held())
                .flat_map(|song| song.files.iter().cloned())
                .collect();
            let Some(song) = songs.get(key) else { return };
            song.prepared = match song.asked {
                Some(false) => Prepared::Released,
                _ => Prepared::OverBudget,
            };
            song.to_hear = false;
            song.files.iter().filter(|file| !others.contains(file)).cloned().collect::<Vec<_>>()
        };
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).forget_players_of(key);
        self.lighting.forget_song(key);
        self.session.release_prepared(key);
        self.media.0.release(files);
        self.pages.give_back();
    }

    /// The tuned takes of the song at `key` listened to ahead.
    fn hear(&self, key: &Path, folder: &Path, opening: u64) {
        let Some(project) = self.session.prepared_state(folder) else {
            return;
        };
        let named = folder.to_string_lossy().into_owned();
        let mut kept = Vec::new();
        for (source, tuning) in tuned_takes(&project) {
            if self.is_over(opening) {
                return;
            }
            kept.extend(self.tuner.take_ahead(named.clone(), source, tuning, self.lighting.rate.hz()));
        }
        // Held till its players, told again what to play, have them.
        let Some(project) = self.session.prepared_state(folder) else {
            return;
        };
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_over(opening) {
            return;
        }
        mix.follow_prepared(key, folder, &project);
    }
}

/// What a song takes held.
struct Sized {
    files: Vec<media::MediaId>,
    bytes: u64,
    whole: u64,
}

impl Sized {
    fn put_in(self, song: &mut Kept) {
        (song.files, song.bytes, song.whole) = (self.files, Some(self.bytes), self.whole);
    }
}

/// The recordings of the song in `folder`, by their full paths, each once:
/// its items' and their takes', and the guides its stretched ones keep
/// their phase with. In reference mode, its references alone: nothing else
/// is ever read. None for a session that doesn't read.
pub(crate) fn recordings(folder: &Path, reference: setlist::Hearing) -> Vec<media::MediaId> {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let file = folder.join(format!("{name}.{}", session_history::EXTENSION));
    let Some(song) = session_text::light_show::read_whole(&file)
        .ok()
        .and_then(|text| session_text::from_text(&text).ok())
    else {
        return Vec::new();
    };
    let song = match reference
        .is_reference()
        .then(|| reference_playback::heard_by_reference(&song, |kind| kind == audio_item::KIND, reference.guide()))
        .flatten()
    {
        Some(heard) => heard,
        None => song,
    };
    let mut sources: Vec<String> = audio_item::sources(song.items.all())
        .map(|source| {
            let path = Path::new(source);
            if path.is_absolute() {
                source.to_owned()
            } else {
                folder.join(path).to_string_lossy().into_owned()
            }
        })
        .collect();
    sources.sort();
    sources.dedup();
    sources.into_iter().map(media::MediaId).collect()
}

#[cfg(test)]
mod tests;
