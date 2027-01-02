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
    strips::{StripLine, StripPoint},
};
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

use super::{
    TELLS, size_of,
    songs::{self, Song},
};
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
    song: Song,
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

    /// Have it open in the window.
    fn open_in_window(&self, song: Song) -> Result<(), String> {
        if self.engine.session_folder().as_deref() == Some(&song.folder) {
            return Ok(());
        }
        let (answer, answered) = mpsc::channel();
        self.now().wanted = Some(Wanted { song, answer });
        answered
            .recv_timeout(OPENS_WITHIN)
            .unwrap_or_else(|_| Err("no window opened it there".into()))
    }

    /// Open `song`, or a `copy` of it.
    fn opened(&self, song: Song, copy: bool) -> Result<Open, String> {
        if self.engine.is_elsewhere() {
            return Err("that computer is itself at a song on another one".into());
        }
        if self.engine.recording() {
            return Err("it's recording there just now".into());
        }
        {
            let mut now = self.now();
            if let Some(opening) = &now.opening {
                return Err(format!("{opening} is still opening there"));
            }
            now.opening = Some(song.name());
        }
        let song = if copy { songs::copied(&self.places, &song) } else { Ok(song) };
        let opened = song.and_then(|song| self.open_in_window(song));
        let mut now = self.now();
        (now.opening, now.holds) = (None, None);
        drop(now);
        opened.map(|()| self.what_is_open())
    }

    fn local_folder(&self) -> Option<std::path::PathBuf> {
        self.engine.session_folder().filter(|_| !self.engine.is_elsewhere())
    }

    fn what_is_open(&self) -> Open {
        // A song played from another computer isn't this one's to give.
        let folder = self.local_folder();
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
        if let Some(Wanted {
            song: Song { folder, .. },
            answer,
        }) = going
        {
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
        if let Some(new) = wanted.song.new {
            // It's there at once: nothing of it is to be read.
            let made = crate::launcher::new_project_in(hub, places, wanted.song.folder, now_ms);
            let made = made.and_then(|_| new.bpm.map_or(Ok(()), |bpm| songs::begin_at(&self.engine, bpm)));
            self.put(TransportAction::SeekNow { seconds: 0.0 });
            let _: Result<(), _> = wanted.answer.send(made);
            return false;
        }
        match crate::launcher::open_project(hub, places, &wanted.song.folder, now_ms) {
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
    fn kits(&self) -> Option<Arc<dyn home_machine::desk::KitLine>> {
        Some(crate::kit::line(self.engine.clone()))
    }

    #[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
    fn review(&self, who: &str, project: u64, title: Option<String>, consent: Option<String>) -> home_machine::desk::ReviewReport {
        super::send_mix::request(&self.engine, who, project, title, consent)
    }

    fn library(&self) -> Vec<home_machine::desk::Listing> {
        songs::library(&self.places, self.open_now().project, self.local_folder().as_deref())
    }

    fn projects(&self) -> Vec<Offered> {
        songs::offered(&self.places, self.local_folder().as_deref())
            .into_iter()
            .map(|(_, offered)| offered)
            .collect()
    }

    fn open(&self, project: u64, copy: bool) -> Result<Open, String> {
        // Another device may have opened the same row since this desk listed it.
        // Join it without stopping playback or seeking back to the beginning.
        if !copy {
            let open = self.what_is_open();
            if open.opening.is_none() && open.project.as_ref().is_some_and(|(id, _)| *id == project) {
                return Ok(open);
            }
        }
        self.opened(songs::find(&self.places, project, self.local_folder().as_deref())?, copy)
    }

    fn new_song(&self, name: &str, bpm: Option<f64>) -> Result<Open, String> {
        self.opened(songs::new_one(&self.places, name, bpm)?, false)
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

    fn listening(&self) -> bool {
        self.engine.show_mode().listening.is_some()
    }

    fn listen(&self, on: bool) {
        self.engine.listening_now(on);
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

    fn strip(&self, point: StripPoint) -> Box<dyn StripLine> {
        self.engine.strip_line(point)
    }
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
        let places = songs::tests::places_in(root.path());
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
        songs::copy_song(&folder, &copy).unwrap();
        here.engine.open(&copy).expect("the copy opens");
        assert_eq!(here.open_now().project.expect("it's open").1, "A song copy");
        assert_eq!(here.engine.came_back(), None, "nothing in it is news");
        let song = project::Project::state(&*here.engine.project);
        assert_eq!(song.tracks.all().len(), 1, "with all that's in the song");
    }

    #[test]
    fn collection_joins_the_open_session_and_lists_each_external_directory_once() {
        let root = tempfile::tempdir().unwrap();
        let places = songs::tests::places_in(root.path());
        let paths: Vec<_> = (0..10).map(|n| root.path().join(format!("External {n}"))).collect();
        let engine = crate::tests::common::engine();
        engine.new_session(&paths[0]).unwrap();
        engine
            .run(actions::Request {
                by: Author::LOCAL,
                action: ProjectFileAction::SaveSession { to: None }.into(),
            })
            .unwrap();
        for path in &paths[1..] {
            std::fs::create_dir(path).unwrap();
            std::fs::write(path.join("Same title.session"), "").unwrap();
        }
        places.note(&paths[0], 1);
        places.add_sessions("Set", &paths).unwrap();
        let mut local = Vec::new();
        let report = places.group_sessions(&mut local, places.recents().list(), Some(&paths[0]));
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(launcher_model::folders_under(local.iter(), &[])["Set"].count, 10);
        let here = Here::new(engine, places);
        let id = project_id(&paths[0].display().to_string());
        let rows = here.library();
        assert_eq!(rows.len(), 10);
        assert!(rows.iter().all(|row| row.folders == ["Set"]));
        assert_eq!(rows.iter().filter(|r| r.open).map(|r| r.project.id).collect::<Vec<_>>(), [id]);
        assert_eq!(here.projects().len(), 10);
        let known = elsewhere_view::Known {
            computers: vec![home_machine::machines::Machine {
                key: "desk".into(),
                name: "Desk".into(),
                offers: true,
                named_itself: false,
                may: Default::default(),
                by_account: None,
            }],
            ..Default::default()
        };
        let mut library = elsewhere_view::Library::default();
        library.heard("desk", Some(rows));
        let remote = library.list(&known, None);
        assert_eq!(launcher_model::folders_under(remote.rows.iter(), &[])["Set"].count, 10);
        assert!(remote.rows.iter().all(|c| c.path.starts_with("device:")));
        let second = project_id(&paths[1].display().to_string());
        assert_eq!(songs::find(&here.places, second, None).unwrap().folder, paths[1]);
        here.engine
            .run(actions::Request {
                by: Author::LOCAL,
                action: track::TrackAction::AddTrack {
                    track: track::Track::new(TrackId(1), "Live"),
                }
                .into(),
            })
            .unwrap();
        here.put(TransportAction::SeekNow { seconds: 13. });
        let before = here.transport().1;
        assert_ne!(before.anchor.0, 0);
        here.open(id, false).unwrap().for_join(Some(id)).unwrap();
        assert_eq!(here.transport().1, before);
        assert_eq!(project::Project::state(&*here.engine.project).tracks.all().len(), 1);
        std::fs::remove_file(paths[1].join("Same title.session")).unwrap();
        assert_eq!(here.library().len(), 9);
        assert!(songs::find(&here.places, second, None).is_err());
        assert_eq!(here.places.group_sessions(&mut Vec::new(), &[], None).unavailable.len(), 1);
    }
}
