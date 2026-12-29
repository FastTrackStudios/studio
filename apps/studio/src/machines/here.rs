//! This computer as a home: what it has, and the song another asks for.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use home_machine::{
    desk::{Hand, House, Offered, Open, project_id},
    effects::{Packed, Reading},
};
use launcher_home::files::Disk;
use media::{MediaId, MediaPeaks};
use mixer::Levels;
use parameters::Address;
use project_file::ProjectFileAction;
use session::Author;
use studio_assembly::remote::Listener;
use studio_engine::Engine;
use telemetry::metric;
use track::TrackId;
use transport::{Transport as _, TransportAction, TransportError, TransportState};

use super::{TELLS, size_of};
use crate::{hub::Hub, launcher::Places, studio::Recording as _};

pub(super) struct Here {
    engine: Arc<Engine>,
    places: launcher_home::Places,
    now: Mutex<Now>,
    /// The frames a second it's offered at; 0 until it is.
    rate: AtomicU32,
}

#[derive(Default)]
struct Now {
    /// To be opened in the window's next frame.
    wanted: Option<Wanted>,
    /// In the window now.
    going: Option<Wanted>,
    /// What's being opened or copied, by name.
    opening: Option<String>,
    /// The open song's folder, and what the song is called.
    named: Option<(PathBuf, String)>,
    /// The open song's size, and when it was counted.
    holds: Option<(Instant, (u32, u32))>,
    told: Option<(Instant, u64)>,
    /// The way in the others take, and since when one of them that didn't
    /// follow to the song open here is led to it.
    door: Option<Arc<session_link::door::Door>>,
    leads: Option<Instant>,
}

struct Wanted {
    folder: PathBuf,
    answer: mpsc::Sender<Result<(), String>>,
}

impl Here {
    pub(super) fn new(engine: Arc<Engine>, places: launcher_home::Places) -> Here {
        Here {
            engine,
            places,
            now: Mutex::default(),
            rate: AtomicU32::new(0),
        }
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The way in the others take: the same for as long as Session runs, for
    /// it knows which of them have the song.
    pub(super) fn door(&self) -> Arc<session_link::door::Door> {
        Arc::clone(self.now().door.get_or_insert_with(|| Arc::new(self.engine.door())))
    }

    pub(super) fn offered_at(&self, rate: u32) {
        self.rate.store(rate, Ordering::Release);
    }

    /// Whether the device plays at another rate than it was offered at; asked
    /// once each time it does.
    pub(super) fn offered_at_another(&self, rate: u32) -> bool {
        let before = self.rate.load(Ordering::Acquire);
        before != 0 && before != rate && self.rate.swap(rate, Ordering::AcqRel) != rate
    }

    /// The projects here, the latest first, each with its folder.
    fn folders(&self) -> Vec<(PathBuf, Offered)> {
        let mut found: Vec<(PathBuf, Offered)> = Vec::new();
        let recents = self.places.recents();
        let recent = recents.list().iter().map(|one| (&one.path, &one.title, one.at));
        let sessions = launcher_home::sessions(&Disk, &self.places.songs);
        let songs = sessions.iter().map(|one| (&one.path, &one.title, one.saved));
        for (path, title, at) in recent.chain(songs) {
            let folder = PathBuf::from(path);
            if found.iter().any(|(there, _)| *there == folder) {
                continue;
            }
            let offered = Offered {
                id: project_id(path),
                name: title.clone(),
                at_ms: u64::try_from(at).unwrap_or(0),
            };
            found.push((folder, offered));
        }
        found.sort_by_key(|(_, offered)| std::cmp::Reverse(offered.at_ms));
        found
    }

    fn open_folder(&self, folder: PathBuf, copy: bool) -> Result<(), String> {
        let folder = if copy {
            copied(&folder, &self.places.songs)?
        } else if self.engine.session_folder().as_deref() == Some(&folder) {
            return Ok(());
        } else {
            folder
        };
        let (answer, answered) = mpsc::channel();
        self.now().wanted = Some(Wanted { folder, answer });
        answered
            .recv_timeout(OPENS_WITHIN)
            .unwrap_or_else(|_| Err("no window opened it there".into()))
    }

    fn what_is_open(&self) -> Open {
        // A song played from another computer isn't this one's to give.
        let folder = self.engine.session_folder().filter(|_| !self.engine.is_elsewhere());
        let project = folder.map(|folder| (project_id(&folder.display().to_string()), self.name_of(&folder)));
        let mut now = self.now();
        let holds = match now.holds {
            Some((at, holds)) if at.elapsed() < COUNTS => holds,
            _ => {
                let holds = size_of(&self.engine);
                now.holds = Some((Instant::now(), holds));
                holds
            }
        };
        Open {
            holds: if project.is_some() { holds } else { (0, 0) },
            project,
            opening: now.opening.clone(),
        }
    }

    /// What the open song, in `folder`, is called, as here and in the list.
    /// Looked up once: another name is another song to whoever follows.
    fn name_of(&self, folder: &Path) -> String {
        if let Some((_, name)) = self.now().named.as_ref().filter(|(there, _)| there == folder) {
            return name.clone();
        }
        // Without the lock, which every frame of the window takes: a disk may be busy.
        let name = studio_engine::song_name(folder);
        self.now().named = Some((folder.to_path_buf(), name.clone()));
        name
    }

    fn put(&self, action: TransportAction) {
        if let Err(why) = self.engine.transport.execute(action) {
            tracing::warn!(error = %why, "the transport didn't move for a song opened from another computer");
        }
    }

    /// A frame of the first window: what's wanted opened in it, and whoever
    /// asked told how that went, as soon as the engine has it. Whether an
    /// open began.
    pub(super) fn step(&self, hub: &mut Hub, places: &Rc<Places>, now_ms: f64, opened: Option<&Result<(), String>>) -> bool {
        if hub.engine_is_opening() {
            return false;
        }
        let going = self.now().going.take();
        if let Some(Wanted { folder, answer }) = going {
            let done = match opened {
                Some(Err(why)) => Err(why.clone()),
                _ if self.engine.session_folder().as_deref() == Some(&folder) => {
                    self.put(TransportAction::SeekNow { seconds: 0.0 });
                    Ok(())
                }
                _ => Err("another song was opened there meanwhile".into()),
            };
            // Whoever asked may have gone.
            let _: Result<(), _> = answer.send(done);
        }
        if hub.opening_in_window() {
            return false;
        }
        let wanted = self.now().wanted.take();
        let Some(wanted) = wanted else { return false };
        // The last song's playing isn't this one's: it waits for Play, at its start.
        if self.engine.transport.state().playing {
            self.put(TransportAction::Stop);
        }
        match crate::launcher::open_project(hub, places, &wanted.folder, now_ms) {
            Ok(()) => {
                self.now().going = Some(wanted);
                true
            }
            Err(why) => {
                let _: Result<(), _> = wanted.answer.send(Err(why));
                false
            }
        }
    }

    /// What those who listen hear, for telemetry: numbers alone.
    pub(super) fn tell(&self, listeners: &[Listener]) {
        if listeners.is_empty() {
            return;
        }
        let missed: u64 = listeners.iter().map(|one| one.missed).sum();
        let mut now = self.now();
        if now.told.is_some_and(|(at, _)| at.elapsed() < TELLS) {
            return;
        }
        let before = now.told.replace((Instant::now(), missed)).map_or(0, |(_, missed)| missed);
        drop(now);
        for one in listeners {
            let Some(delay) = one.delay else { continue };
            tracing::info!(
                { metric::REMOTE_DELAY_MS } = delay.as_secs_f64() * 1e3,
                { metric::REMOTE_ROUND_TRIP_MS } = one.round_trip.as_secs_f64() * 1e3,
                end = "home",
                route = if one.direct { "direct" } else { "relay" },
                "this computer's song heard on another"
            );
        }
        tracing::info!(
            { metric::REMOTE_MISSED_FRAMES } = missed.saturating_sub(before),
            end = "home",
            "sound that wasn't sent in time"
        );
    }
}

/// The longest a song is waited for as it opens in the window.
const OPENS_WITHIN: Duration = Duration::from_secs(300);
const COUNTS: Duration = Duration::from_millis(500);
/// How long a page from before an update is told what became of it: it's read.
const LEADS: Duration = Duration::from_secs(8);

impl House for Here {
    fn projects(&self) -> Vec<Offered> {
        self.folders().into_iter().map(|(_, offered)| offered).collect()
    }

    fn open(&self, project: u64, copy: bool) -> Result<Open, String> {
        if self.engine.is_elsewhere() {
            return Err("that computer is itself at a song on another one".into());
        }
        if self.engine.recording() {
            return Err("it's recording there just now".into());
        }
        let (folder, offered) = self
            .folders()
            .into_iter()
            .find(|(_, offered)| offered.id == project)
            .ok_or("that song isn't there any more")?;
        {
            let mut now = self.now();
            if let Some(opening) = &now.opening {
                return Err(format!("{opening} is still opening there"));
            }
            now.opening = Some(offered.name);
        }
        let opened = self.open_folder(folder, copy);
        let mut now = self.now();
        (now.opening, now.holds) = (None, None);
        drop(now);
        opened.map(|()| self.what_is_open())
    }

    fn open_now(&self) -> Open {
        let open = self.what_is_open();
        let mut now = self.now();
        if now.door.as_ref().is_some_and(|door| door.finds_one_behind()) {
            tracing::warn!("a page or an app elsewhere didn't follow to the song open here: led to it");
            now.leads = Some(Instant::now());
        }
        if open.opening.is_none() && now.leads.is_some_and(|since| since.elapsed() < LEADS) {
            open.for_one_behind()
        } else {
            open
        }
    }

    fn make_move(&self, action: TransportAction) -> Result<(), TransportError> {
        self.engine.played().execute(action)
    }

    fn transport(&self) -> (u64, TransportState) {
        (self.engine.transport.now(), self.engine.transport.sent())
    }

    fn levels(&self) -> (u64, Levels, Vec<(TrackId, Levels)>) {
        let levels = self.engine.levels().levels();
        (self.engine.transport.now(), levels.master, levels.tracks.into_iter().collect())
    }

    fn measure_afresh(&self) {
        self.engine.levels().measure_master_afresh();
    }

    fn save(&self) {
        let saved = self.engine.run(actions::Request {
            by: Author::LOCAL,
            action: ProjectFileAction::SaveSession { to: None }.into(),
        });
        if let Err(why) = saved {
            tracing::warn!(%why, "the song wasn't saved as another computer asked");
        }
    }

    fn hand(&self, on: Address, does: Hand) {
        self.engine.hand_from_away(on, does);
    }

    fn hands_off(&self) {
        self.engine.away_hands_off();
    }

    fn peaks(&self, media: &MediaId, _fine: bool) -> Option<MediaPeaks> {
        media::PeakStore::peaks(&*self.engine.peaks, media.clone()).map(|peaks| (*peaks).clone())
    }

    fn effects(&self, slots: &[u64]) -> Reading {
        let shows = |slot: &u64| Some((*slot, self.engine.effect_feeds(*slot).ok()?.map(|feeds| Packed::of(&feeds))));
        Reading {
            clock: self.engine.transport.now(),
            effects: slots.iter().filter_map(shows).collect(),
        }
    }
}

/// A copy of the song in `from`, called as its new folder `to` is.
fn copy_song(from: &Path, to: &Path) -> std::io::Result<()> {
    copy_folder(from, to)?;
    let files = std::fs::read_dir(to)?.filter_map(|entry| Some(entry.ok()?.path()));
    let texts: Vec<PathBuf> = files
        .filter(|file| file.extension().is_some_and(|ending| ending == "session") && file.is_file())
        .collect();
    // Which of several is the song's, its history knows by its name.
    if let ([text], Some(name)) = (&texts[..], to.file_name()) {
        std::fs::rename(text, to.join(format!("{}.session", name.to_string_lossy())))?;
    }
    Ok(())
}

/// The song in `folder` as a new one in `songs`, which is made if nobody has
/// yet, and never where its drive goes: where the copy is.
fn copied(folder: &Path, songs: &Path) -> Result<PathBuf, String> {
    launcher_home::drive::make(songs)?;
    let name = format!("{} copy", studio_engine::song_name(folder));
    let to = launcher_home::new_project_folder(songs, Some(&name));
    copy_song(folder, &to).map_err(|why| format!("the song couldn't be copied: {why}"))?;
    Ok(to)
}

/// A song's folder and all that's in it, in a new folder; without the lock of
/// whoever has it open. Files share their disk space where the disk can.
fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (path, name) = (entry.path(), entry.file_name());
        if name == ".lock" {
            continue;
        }
        if path.is_dir() {
            copy_folder(&path, &to.join(name))?;
        } else {
            std::fs::copy(&path, to.join(name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_in_a_folder_called_mix_is_offered_and_open_by_its_own_name() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("A song").join("Mix");
        let made = crate::tests::common::engine();
        made.new_session(&folder).expect("a song");
        let track = track::Track::new(TrackId(1), "Bass");
        for action in [
            track::TrackAction::AddTrack { track }.into(),
            ProjectFileAction::SaveSession { to: None }.into(),
        ] {
            let by = Author::LOCAL;
            made.run(actions::Request { by, action }).expect("it's done");
        }
        made.finish();
        std::fs::rename(folder.join("Mix.session"), folder.join("A song.session")).unwrap();
        let places = launcher_home::Places {
            songs: root.path().join("Songs"),
            setlists: root.path().join("Setlists"),
            recent_file: Some(root.path().join("recent.json")),
            presets: root.path().join("Presets"),
            person: None,
        };
        places.note(&folder, 1);
        let engine = crate::tests::common::engine();
        engine.open(&folder).expect("it opens");
        let here = Here::new(engine, places);
        let offered = here.projects();
        let [song] = &offered[..] else {
            panic!("it's offered once: {offered:?}")
        };
        assert_eq!(song.name, "A song");
        assert_eq!(here.open_now().project, Some((song.id, "A song".into())));

        let copy = root.path().join("Songs").join("A song copy");
        std::fs::create_dir(root.path().join("Songs")).unwrap();
        copy_song(&folder, &copy).unwrap();
        here.engine.open(&copy).expect("the copy opens");
        assert_eq!(here.open_now().project.expect("it's open").1, "A song copy");
        assert_eq!(here.engine.came_back(), None, "nothing in it is news");
        let song = project::Project::state(&*here.engine.project);
        assert_eq!(song.tracks.all().len(), 1, "with all that's in the song");
    }

    #[test]
    fn a_copy_has_everything_but_the_lock() {
        let root = std::env::temp_dir().join(format!("machines-copy-{}", std::process::id()));
        let from = root.join("Song");
        std::fs::create_dir_all(from.join("Media")).unwrap();
        for file in ["Song.session", ".lock", "Media/bass.wav"] {
            std::fs::write(from.join(file), file).unwrap();
        }
        copy_folder(&from, &root.join("Song copy")).unwrap();
        let there = |file: &str| root.join("Song copy").join(file).exists();
        assert!(there("Song.session") && there("Media/bass.wav") && !there(".lock"));
        assert!(copy_folder(&from, &root.join("Song copy")).is_err(), "never over one that's there");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn no_copy_is_made_where_the_songs_drive_goes() {
        let root = tempfile::tempdir().unwrap();
        let (river, songs) = (root.path().join("River"), root.path().join("Songs"));
        std::fs::create_dir(&river).unwrap();
        std::fs::write(river.join("River.session"), "a song").unwrap();
        let gone = Path::new("/mnt/A drive that never was/Songs");
        assert_eq!(
            copied(&river, gone).unwrap_err(),
            "The drive “A drive that never was” isn’t connected: /mnt/A drive that never was/Songs"
        );
        assert!(!gone.exists());
        let copy = copied(&river, &songs).unwrap();
        assert_eq!(copy, songs.join("River copy"), "a first song makes the folder");
        assert!(copy.join("River copy.session").is_file(), "and its file is called as it is");
    }
}
