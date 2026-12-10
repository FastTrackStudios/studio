//! Studio's engine in this process (`studio-engine`, the one the desktop
//! runs): iOS runs no second process, so the phone plays and edits the set
//! itself. Load on demand (`docs/devices-and-modes.md`): nothing starts
//! until a press plays the set, opens a Session tab or loads Signal's rig.
//! The phone plays locally by default: the set heard by its references
//! (the bundled proxies; `scripts/bundle/ios.sh`), its own transport.
//!
//! The engine opens the app's `Songs/` and `Setlists/` as its setlists
//! (the same folders `library` reads) and plays the set with its own
//! setlist player: opening a setlist, going to a song, playing through
//! with roll-on, as desktop Home's Listen and Play do (`studio::launcher`).
//!
//! One engine for the whole app, a context (`phone_pages::use_engine`):
//! every page that needs it takes `PhoneEngine` from the context and asks
//! [`PhoneEngine::engine`] (started then if it isn't). Ignition's local
//! busk does the same: the desk's presses and playback through the engine's
//! actions (`Engine::run`, `playback.*`), its lighting out to the in-process
//! stage through [`PhoneEngine::send_lights_to`] (kept across a restart).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use launcher_model::RunningOrder;
use setlist::{EntryId, Hearing, PerformAction, SetPerformer as _, SetlistId};
use studio_engine::{Config, Engine, EngineAction, Output};
use transport::{Transport as _, TransportAction};

use crate::library::Folders;

/// Where the set is now, as the engine has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Now {
    /// The setlist open, and the song entry loaded.
    pub setlist: Option<SetlistId>,
    pub entry: Option<EntryId>,
    pub playing: bool,
    /// Seconds into the song loaded.
    pub seconds: f64,
    /// Heard with the guide.
    pub guide: bool,
}

impl Now {
    /// The loaded song's place among `order`'s songs, when `order` is the setlist open.
    pub fn song_in(&self, order: &RunningOrder) -> Option<usize> {
        (self.setlist.as_ref() == Some(&order.id)).then_some(())?;
        let entry = self.entry?;
        order.songs().iter().position(|row| row.entry == entry)
    }
}

/// How the engine was opened: what a restart keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    /// Input channels (the rig's instrument): none until Signal's Load
    /// asks, so listening never asks for the microphone.
    pub inputs: u16,
    pub output: Output,
}

/// The engine, started on first use and kept. Cheap to clone (a handle).
#[derive(Clone)]
pub struct PhoneEngine {
    folders: Rc<Folders>,
    output: Output,
    running: Rc<RefCell<Option<(Arc<Engine>, Opened)>>>,
    /// Where the lighting outlet's DMX goes (Ignition's stage), put back
    /// on the engine when it starts again.
    lights: Rc<RefCell<Option<dmx_out::DmxOutRef>>>,
    /// Presses that load songs, run off the window's thread ([`PhoneEngine::soon`]).
    jobs: Arc<Jobs>,
}

/// A press's work on the engine, off the window's thread.
type Job = Box<dyn FnOnce() -> Result<(), String> + Send>;

/// The thread presses run on, one after another in the order pressed:
/// opening a song reads its session (half a second to two on a phone),
/// and the setlist player holds its lock all the while, so the window
/// never waits on it: where the set is ([`PhoneEngine::now`]) is the last
/// reading until the job is done.
#[derive(Default)]
struct Jobs {
    send: Mutex<Option<mpsc::Sender<Job>>>,
    /// Jobs pressed and not done yet.
    pending: AtomicUsize,
    /// Where the set was when last read.
    last: Mutex<Now>,
    /// What a job was refused, for the window to say.
    refused: Mutex<Vec<String>>,
}

impl PartialEq for PhoneEngine {
    fn eq(&self, other: &PhoneEngine) -> bool {
        Rc::ptr_eq(&self.running, &other.running)
    }
}

impl PhoneEngine {
    /// The engine for `folders`, not started: it plays through the sound
    /// card (`Output::Null` in tests).
    pub fn new(folders: Folders, output: Output) -> PhoneEngine {
        PhoneEngine { folders: Rc::new(folders), output, running: Rc::default(), lights: Rc::default(), jobs: Arc::default() }
    }

    /// `job` run on the engine's press thread, after any pressed before it;
    /// a refusal kept for [`PhoneEngine::refusals`].
    fn soon(&self, job: impl FnOnce() -> Result<(), String> + Send + 'static) {
        let jobs = self.jobs.clone();
        let mut send = jobs.send.lock().unwrap_or_else(PoisonError::into_inner);
        if send.is_none() {
            let (sender, received) = mpsc::channel::<Job>();
            let worker = jobs.clone();
            let spawned = std::thread::Builder::new().name("phone engine presses".into()).spawn(move || {
                for job in received {
                    let _span = tracing::info_span!("studio_ios.press").entered();
                    if let Err(why) = job() {
                        tracing::warn!(error = %why, "studio-ios: a press was refused");
                        worker.refused.lock().unwrap_or_else(PoisonError::into_inner).push(why);
                    }
                    worker.pending.fetch_sub(1, Ordering::AcqRel);
                }
            });
            match spawned {
                Ok(_) => *send = Some(sender),
                Err(why) => {
                    drop(send);
                    tracing::warn!(%why, "studio-ios: no thread for presses: run here");
                    if let Err(why) = job() {
                        jobs.refused.lock().unwrap_or_else(PoisonError::into_inner).push(why);
                    }
                    return;
                }
            }
        }
        jobs.pending.fetch_add(1, Ordering::AcqRel);
        if let Some(sender) = send.as_ref()
            && sender.send(Box::new(job)).is_err()
        {
            jobs.pending.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// Whether a press is still being done on the engine.
    pub fn busy(&self) -> bool {
        self.jobs.pending.load(Ordering::Acquire) > 0
    }

    /// What presses were refused since last asked.
    pub fn refusals(&self) -> Vec<String> {
        std::mem::take(&mut *self.jobs.refused.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Listen (`Does::Listen`, [`listen_on`]), done off the window's thread.
    ///
    /// # Errors
    ///
    /// The engine didn't start (the rest is said by [`PhoneEngine::refusals`]).
    pub fn listen_soon(&self, setlist: &SetlistId, from: Option<EntryId>) -> Result<(), String> {
        let (engine, setlist) = (self.engine()?, setlist.clone());
        self.soon(move || listen_on(&engine, &setlist, from));
        Ok(())
    }

    /// Play the set (`Does::PlaySetlist`, [`play_on`]), done off the window's thread.
    ///
    /// # Errors
    ///
    /// As [`PhoneEngine::listen_soon`].
    pub fn play_set_soon(&self, setlist: &SetlistId, from: Option<EntryId>, full: bool) -> Result<(), String> {
        let (engine, setlist) = (self.engine()?, setlist.clone());
        self.soon(move || play_on(&engine, &setlist, from, full));
        Ok(())
    }

    /// The now-playing bar's play (Listen on the song loaded), off the window's thread.
    ///
    /// # Errors
    ///
    /// Nothing is loaded.
    pub fn toggle_soon(&self) -> Result<(), String> {
        let setlist = self.now().setlist.ok_or("nothing is loaded")?;
        self.listen_soon(&setlist, None)
    }

    /// The now-playing bar's song before or after ([`step_on`]),
    /// off the window's thread.
    ///
    /// # Errors
    ///
    /// Nothing is loaded.
    pub fn step_song_soon(&self, by: isize) -> Result<(), String> {
        let engine = self.started().ok_or("nothing is loaded")?;
        self.soon(move || step_on(&engine, by));
        Ok(())
    }

    /// Song `entry` of `setlist` loaded and sought to `seconds` (a press on
    /// the song bar), off the window's thread.
    ///
    /// # Errors
    ///
    /// As [`PhoneEngine::listen_soon`].
    pub fn seek_soon(&self, setlist: &SetlistId, entry: EntryId, seconds: f64) -> Result<(), String> {
        let (engine, setlist) = (self.engine()?, setlist.clone());
        self.soon(move || {
            load_on(&engine, &setlist, entry)?;
            engine.execute(EngineAction::Transport(TransportAction::Seek { seconds })).map_err(|why| why.to_string())
        });
        Ok(())
    }

    /// The engine if it's started; never starts it.
    pub fn started(&self) -> Option<Arc<Engine>> {
        self.running.borrow().as_ref().map(|(engine, _)| engine.clone())
    }

    /// The engine, started now if it isn't (the audio session set for
    /// playback first, on a phone).
    ///
    /// # Errors
    ///
    /// The sound card didn't open.
    pub fn engine(&self) -> Result<Arc<Engine>, String> {
        self.with_inputs(0)
    }

    /// The engine with at least `inputs` input channels: started with
    /// them, or started again with them (the set reopened on the song it
    /// was on, stopped), for Signal's rig.
    ///
    /// # Errors
    ///
    /// The sound card didn't open.
    pub fn with_inputs(&self, inputs: u16) -> Result<Arc<Engine>, String> {
        let was = self.running.borrow().clone();
        if let Some((engine, opened)) = &was
            && opened.inputs >= inputs
        {
            return Ok(engine.clone());
        }
        let now = was.as_ref().map(|(engine, _)| now_of(engine));
        // The old engine's sound card closed before the new one opens.
        drop(self.running.borrow_mut().take());
        drop(was);
        crate::audio_session::activate(inputs > 0);
        let opened = Opened { inputs, output: self.output };
        let engine = Arc::new(start(&self.folders, opened)?);
        tracing::info!(device = %engine.device_name(), inputs, "studio-ios: the engine started in this process");
        if let Some(out) = self.lights.borrow().clone() {
            engine.set_dmx_out(Some(out));
        }
        if let Some(Now { setlist: Some(setlist), entry, .. }) = now
            && let Err(why) = open_set(&engine, &setlist, entry)
        {
            tracing::warn!(error = %why, "studio-ios: the set wasn't opened again after the engine restarted");
        }
        *self.running.borrow_mut() = Some((engine.clone(), opened));
        Ok(engine)
    }

    /// The lighting outlet's DMX sent to `out` (Ignition's in-process
    /// stage), now and after any restart; none stops it. Doesn't start the
    /// engine: it takes it when it does.
    pub fn send_lights_to(&self, out: Option<dmx_out::DmxOutRef>) {
        self.lights.borrow_mut().clone_from(&out);
        if let Some(engine) = self.started() {
            engine.set_dmx_out(out);
        }
    }

    /// Where the set is now; nothing playing when the engine isn't started.
    /// While a press is being done (`soon`), the last reading: the
    /// setlist player is busy loading a song.
    pub fn now(&self) -> Now {
        if self.busy() {
            return self.jobs.last.lock().unwrap_or_else(PoisonError::into_inner).clone();
        }
        let now = self.started().map(|engine| now_of(&engine)).unwrap_or_default();
        self.jobs.last.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&now);
        now
    }

    /// Listen (`Does::Listen`): the set heard by its references from
    /// `from` (else its first song); the song playing paused, on again
    /// when paused. Opens the set when it isn't the one loaded.
    ///
    /// # Errors
    ///
    /// The engine didn't start, or the setlist player refused (the words).
    #[cfg(test)]
    pub fn listen(&self, setlist: &SetlistId, from: Option<EntryId>) -> Result<(), String> {
        listen_on(&*self.engine()?, setlist, from)
    }

    /// The set loaded on `entry` of `setlist` without playing: a Session
    /// tab opening the song shown in the engine. Nothing changes when it's
    /// loaded already.
    ///
    /// # Errors
    ///
    /// As [`PhoneEngine::listen`].
    pub fn load_song(&self, setlist: &SetlistId, entry: EntryId) -> Result<Arc<Engine>, String> {
        let engine = self.engine()?;
        load_on(&engine, setlist, entry)?;
        Ok(engine)
    }

    /// The now-playing bar's play: the set loaded paused, or on again
    /// where it was (as Listen on the song loaded).
    ///
    /// # Errors
    ///
    /// Nothing is loaded, or the transport refused.
    #[cfg(test)]
    pub fn toggle(&self) -> Result<(), String> {
        let setlist = self.now().setlist.ok_or("nothing is loaded")?;
        self.listen(&setlist, None)
    }

    /// The now-playing bar's song before (`by` < 0) or after, playing on
    /// when it was; back, to the song's start first when a few seconds in.
    ///
    /// # Errors
    ///
    /// Nothing is loaded, or there's no song there.
    #[cfg(test)]
    pub fn step_song(&self, by: isize) -> Result<(), String> {
        step_on(&*self.started().ok_or("nothing is loaded")?, by)
    }

    /// The guide heard with the references, or not.
    ///
    /// # Errors
    ///
    /// The setlist player refused.
    pub fn toggle_guide(&self) -> Result<(), String> {
        let Some(engine) = self.started() else { return Ok(()) };
        let by = if engine.hearing().guide() { Hearing::Reference } else { Hearing::ReferenceWithGuide };
        engine.hear(by).map_err(|why| why.to_string())
    }

    /// A transport action on the song loaded (the views' and the bar's).
    ///
    /// # Errors
    ///
    /// No engine yet, or the transport refused.
    pub fn transport(&self, action: TransportAction) -> Result<(), String> {
        let engine = self.started().ok_or("nothing is loaded")?;
        engine.execute(EngineAction::Transport(action)).map_err(|why| why.to_string())
    }

    /// The song playing to the section before (`by` < 0) or after: the
    /// arrangement's Back and Forward (a section's start, or the one before
    /// when just past it).
    ///
    /// # Errors
    ///
    /// As [`PhoneEngine::transport`].
    pub fn step_section(&self, by: isize) -> Result<(), String> {
        let engine = self.started().ok_or("nothing is loaded")?;
        let project = project::Project::state(&*engine.project);
        let at = now_of(&engine).seconds;
        let mut starts: Vec<f64> = project.marks.regions().iter().map(|region| region.start).collect();
        starts.sort_by(f64::total_cmp);
        let seconds = section_step(&starts, at, by, project.end());
        self.transport(TransportAction::Seek { seconds })
    }
}

/// Listen on `engine` (`Does::Listen`): the set heard by its references
/// from `from` (else its first song); the song playing paused, on again
/// when paused. Opens the set when it isn't the one loaded.
fn listen_on(engine: &Engine, setlist: &SetlistId, from: Option<EntryId>) -> Result<(), String> {
    let now = now_of(engine);
    let same_set = now.setlist.as_ref() == Some(setlist);
    let same_song = same_set && (from.is_none() || from == now.entry);
    if !engine.hearing().is_reference() {
        engine.hear(Hearing::Reference).map_err(|why| why.to_string())?;
    }
    if same_song {
        let action = if now.playing { TransportAction::Stop } else { TransportAction::Play };
        return engine.execute(EngineAction::Transport(action)).map_err(|why| why.to_string());
    }
    if same_set {
        let entry = from.ok_or("no song to go to")?;
        engine.perform(PerformAction::GoToSong { entry }).map_err(|why| why.to_string())?;
    } else {
        open_set(engine, setlist, from)?;
    }
    engine.perform(PerformAction::PlaySetlist).map_err(|why| why.to_string())
}

/// Play the set on `engine` (`Does::PlaySetlist`): opened from `from`
/// and played; `full`, every track heard, as made (only what's on the
/// phone sounds), else by its references.
fn play_on(engine: &Engine, setlist: &SetlistId, from: Option<EntryId>, full: bool) -> Result<(), String> {
    let now = now_of(engine);
    if now.setlist.as_ref() != Some(setlist) {
        open_set(engine, setlist, from)?;
    } else if let Some(entry) = from.filter(|entry| Some(*entry) != now.entry) {
        engine.perform(PerformAction::GoToSong { entry }).map_err(|why| why.to_string())?;
    }
    let by = if full { Hearing::Stems } else { Hearing::Reference };
    if engine.hearing() != by {
        engine.hear(by).map_err(|why| why.to_string())?;
    }
    engine.perform(PerformAction::PlaySetlist).map_err(|why| why.to_string())
}

/// Song `entry` of `setlist` loaded on `engine` ([`PhoneEngine::load_song`]).
fn load_on(engine: &Engine, setlist: &SetlistId, entry: EntryId) -> Result<(), String> {
    let now = now_of(engine);
    if now.setlist.as_ref() != Some(setlist) {
        open_set(engine, setlist, Some(entry))?;
    } else if now.entry != Some(entry) {
        engine.perform(PerformAction::GoToSong { entry }).map_err(|why| why.to_string())?;
    }
    Ok(())
}

/// The song before (`by` < 0) or after on `engine`, playing on when it
/// was; back, to the song's start first when a few seconds in.
fn step_on(engine: &Engine, by: isize) -> Result<(), String> {
    const RESTART_AFTER: f64 = 3.0;
    let now = now_of(engine);
    if by < 0 && now.seconds > RESTART_AFTER {
        return engine.execute(EngineAction::Transport(TransportAction::Seek { seconds: 0.0 })).map_err(|why| why.to_string());
    }
    let action = if by < 0 { PerformAction::PreviousSong } else { PerformAction::NextSong };
    engine.perform(action).map_err(|why| why.to_string())?;
    if now.playing {
        engine.perform(PerformAction::PlaySetlist).map_err(|why| why.to_string())?;
    }
    Ok(())
}

/// Where a step of `by` sections from `at` lands, given the sections'
/// `starts`: back, to the start of the section `at` is in (or the one
/// before when within a second of its start); forward, to the next start
/// (the song's `end` past the last).
pub fn section_step(starts: &[f64], at: f64, by: isize, end: f64) -> f64 {
    const JUST_PAST: f64 = 1.0;
    if by < 0 {
        let before: Vec<f64> = starts.iter().copied().filter(|start| *start <= at).collect();
        match before.as_slice() {
            [] => 0.0,
            [.., previous, last] if at - last < JUST_PAST => *previous,
            [.., last] if at - last < JUST_PAST => 0.0,
            [.., last] => *last,
        }
    } else {
        starts.iter().copied().find(|start| *start > at + 1e-6).unwrap_or(end)
    }
}

/// The phone's own effects, beside its songs: `<Documents>/Lighting/Effects`.
fn effects_folder(folders: &Folders) -> std::path::PathBuf {
    folders.songs.parent().unwrap_or(&folders.songs).join("Lighting").join("Effects")
}

/// The engine as `opened` says, the folders open as its setlists.
fn start(folders: &Folders, opened: Opened) -> Result<Engine, String> {
    let config = Config {
        output: opened.output,
        inputs: opened.inputs,
        // A phone's buffer: what iOS gives a playback session by default.
        block_frames: 512,
        // Only the song playing in memory: a set's songs made ready ahead
        // (their references decoded whole, their lights built) grew the
        // phone by gigabytes and iOS stopped it (TestFlight 1796931749).
        prepare_set: false,
        ..Config::default()
    };
    let engine = studio_engine::start(config).map_err(|why| format!("the sound didn't start: {why}"))?;
    engine.execute(EngineAction::Transport(TransportAction::SetMetronome { on: false })).map_err(|why| why.to_string())?;
    engine.open_setlists(setlist_files::Folders { songs: folders.songs.clone(), setlists: folders.setlists.clone() });
    // The effect library (the shipped effects, in the program, with the
    // phone's own `Lighting/Effects` over them), as desktop Studio opens
    // it: without it every look is colour only, no movement.
    engine.open_effect_library(&effects_folder(folders));
    Ok(engine)
}

/// `setlist` opened on `engine` from `from`, heard as the engine hears now.
fn open_set(engine: &Engine, setlist: &SetlistId, from: Option<EntryId>) -> Result<(), String> {
    let _span = tracing::info_span!("studio_ios.open_set", setlist = %setlist.0).entered();
    let open = engine.performer().and_then(|performer| performer.performance()).is_some();
    if open {
        engine.perform(PerformAction::CloseSetlist).map_err(|why| why.to_string())?;
    }
    engine.perform(PerformAction::OpenSetlist { setlist: setlist.clone(), from }).map_err(|why| why.to_string())
}

/// Where `engine`'s set is now.
fn now_of(engine: &Engine) -> Now {
    let performance = engine.performer().and_then(|performer| performer.performance());
    let state = engine.transport.state();
    let seconds = state.rate.seconds(state.position_at(engine.transport.now())).0.max(0.0);
    Now {
        setlist: performance.as_ref().map(|performance| performance.setlist.clone()),
        entry: performance.as_ref().map(|performance| performance.current),
        playing: state.playing,
        seconds,
        guide: engine.hearing().guide(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library;
    use launcher_model::RowKind;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    /// The made-up library, its first song given a `Reference` track
    /// playing `Proxies/1.wav` (a bundled proxy, by the song's folder), one
    /// level all through. The folders, the setlist and that song's folder.
    fn library_with_a_reference(root: &Path) -> (Folders, SetlistId, PathBuf) {
        let folders = Folders::in_root(root);
        library::give_made_up(&folders, 20_000).unwrap();
        let id = library::setlist_named(&folders, library::MADE_UP_SET).unwrap();
        let order = library::running_order(&folders, &id).unwrap();
        let RowKind::Song { folder: Some(folder), .. } = &order.songs()[0].what else { panic!("the first song is on this phone") };
        let folder = PathBuf::from(folder);
        let wav = folder.join("Proxies/1.wav");
        std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
        let spec = hound::WavSpec { channels: 1, sample_rate: 48_000, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut writer = hound::WavWriter::create(&wav, spec).unwrap();
        (0..48_000 * 20).for_each(|_| writer.write_sample(0.25_f32).unwrap());
        writer.finalize().unwrap();
        let mut project = library::read_session(&folder).unwrap();
        let track = track::TrackId(9_001);
        project.apply_mut(&project::ProjectAction::Track(track::TrackAction::AddTrack { track: track::Track::new(track, "Reference") })).unwrap();
        let mut item = item::Item::new(item::ItemId(9_001), track, "audio", 0.0, 20.0);
        item.data.insert("source".into(), item::KindValue::Text("Proxies/1.wav".into()));
        project.apply_mut(&project::ProjectAction::Item(item::ItemAction::AddItem { item })).unwrap();
        std::fs::write(library::session_file(&folder).unwrap(), session_text::to_text(&project)).unwrap();
        (folders, id, folder)
    }

    /// Waits (a few seconds at most) for `until` to hold of where the set is.
    fn wait(phone: &PhoneEngine, what: &str, until: impl Fn(&Now) -> bool) -> Now {
        let started = Instant::now();
        loop {
            let now = phone.now();
            if until(&now) {
                return now;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "{what}: {now:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// This process's resident memory, MB (Linux; 0 elsewhere).
    fn resident_mb() -> f64 {
        let pages = std::fs::read_to_string("/proc/self/statm").ok().and_then(|text| text.split_whitespace().nth(1)?.parse::<f64>().ok());
        pages.map_or(0.0, |pages| pages * 4096.0 / 1_048_576.0)
    }

    /// Memory while `phone` plays `setlist` for `seconds`: (at the start,
    /// the most after), MB. Said each second.
    fn memory_playing(phone: &PhoneEngine, setlist: &SetlistId, seconds: u64) -> (f64, f64) {
        phone.listen(setlist, None).unwrap();
        wait(phone, "playing", |now| now.playing);
        std::thread::sleep(Duration::from_secs(2));
        let start = resident_mb();
        let mut most = start;
        for n in 0..seconds {
            std::thread::sleep(Duration::from_secs(1));
            most = most.max(resident_mb());
            eprintln!("playing {n}s: {:.0} MB ({:+.0})", resident_mb(), resident_mb() - start);
        }
        (start, most)
    }

    /// The phone's engine makes no song of a set ready ahead: each one's
    /// session, lights and files whole in memory, for a set's worth of
    /// songs, grew the TestFlight build 1796931749 by gigabytes and iOS
    /// stopped it. Only the song played is loaded.
    #[test]
    fn a_set_opened_on_the_phone_makes_no_song_ready_ahead() {
        let root = tempfile::tempdir().unwrap();
        let (folders, id, _) = library_with_a_reference(root.path());
        let phone = PhoneEngine::new(folders, Output::Null);
        phone.listen(&id, None).unwrap();
        wait(&phone, "playing", |now| now.playing);
        let engine = phone.started().unwrap();
        let started = Instant::now();
        let ready = loop {
            let ready = engine.setlist_ready().expect("a set open");
            if ready.done || started.elapsed() > Duration::from_secs(10) {
                break ready;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!((ready.songs, ready.loaded), (0, 0), "no song made ready ahead: {ready:?}");
    }

    /// A phone is stopped for its memory (iOS's jetsam: no crash report, no
    /// crash file) long before a song ends if playing grows it: the
    /// TestFlight build 1796931749 grew ~60 MB a second playing the recital
    /// and was killed. Playing holds its memory. The process's memory: run
    /// alone (`-- --ignored --test-threads=1 holds_its_memory`).
    #[test]
    #[ignore = "measures the whole process's memory: run alone"]
    fn playing_holds_its_memory() {
        let root = tempfile::tempdir().unwrap();
        let (folders, id, _) = library_with_a_reference(root.path());
        let phone = PhoneEngine::new(folders, Output::Null);
        let (start, most) = memory_playing(&phone, &id, 10);
        assert!(most - start < 100.0, "playing grew {:.0} MB in 10 s", most - start);
    }

    /// The same on the recital (`STUDIO_IOS_RECITAL`), and song after song.
    #[test]
    #[ignore = "measures the whole process's memory: run alone"]
    fn playing_the_recital_holds_its_memory() {
        let Some((_root, folders)) = recital_copy() else { return };
        let id = library::setlist_named(&folders, "JT's Senior Recital").expect("the recital's setlist");
        let phone = PhoneEngine::new(folders, Output::Null);
        let (start, most) = memory_playing(&phone, &id, 15);
        assert!(most - start < 150.0, "playing the recital grew {:.0} MB in 15 s", most - start);
        // Song after song: each one's memory let go for the next's, so the
        // second four songs add nothing to what the first four took.
        let mut after = Vec::new();
        for _ in 0..8 {
            phone.step_song(1).unwrap();
            let mut most = 0.0_f64;
            for _ in 0..4 {
                std::thread::sleep(Duration::from_secs(1));
                most = most.max(resident_mb());
            }
            eprintln!("a song on: {most:.0} MB ({:+.0})", most - start);
            after.push(most);
        }
        let (four, eight) = (after[3], after[7]);
        assert!(eight - four < 100.0, "songs 5 to 8 grew the recital {:.0} MB more than songs 1 to 4 had ({:.0} MB)", eight - four, four - start);
    }

    /// The phone's engine serves the shipped effect library, as desktop
    /// Studio's does: Ignition's looks find their movement in it.
    #[test]
    fn the_engine_serves_the_shipped_effect_library() {
        let root = tempfile::tempdir().unwrap();
        let (folders, _, _) = library_with_a_reference(root.path());
        let phone = PhoneEngine::new(folders, Output::Null);
        let engine = phone.engine().unwrap();
        let listed = engine
            .run(actions::Request { by: session::Author::LOCAL, action: actions::Action::EffectLibrary(effect_library::EffectLibraryAction::ListEffectFiles) })
            .unwrap()
            .expect("the effect library answers");
        let count = listed.as_array().map_or(0, Vec::len);
        assert!(count > 100, "the shipped effects are listed, not {count}");
    }

    #[test]
    fn listen_plays_the_set_in_this_process_its_position_advances_and_its_reference_is_heard() {
        let root = tempfile::tempdir().unwrap();
        let (folders, id, _) = library_with_a_reference(root.path());
        let order = library::running_order(&folders, &id).unwrap();
        let phone = PhoneEngine::new(folders, Output::Null);
        assert!(phone.started().is_none(), "nothing starts until it's used");
        phone.listen(&id, None).unwrap();
        let now = wait(&phone, "playing, past the start", |now| now.playing && now.seconds > 0.3);
        assert_eq!(now.song_in(&order), Some(0), "the set's first song");
        let engine = phone.started().expect("started by Listen");
        assert!(engine.hearing().is_reference(), "the phone listens by the references");
        let started = Instant::now();
        while engine.device_heard().unwrap().loudest() < 0.2 {
            assert!(started.elapsed() < Duration::from_secs(10), "the reference proxy, by the song's folder, is heard");
            std::thread::sleep(Duration::from_millis(10));
        }

        // Listen again: paused; again: on from where it was.
        phone.listen(&id, None).unwrap();
        let paused = wait(&phone, "paused", |now| !now.playing);
        std::thread::sleep(Duration::from_millis(100));
        assert!((phone.now().seconds - paused.seconds).abs() < 0.05, "paused stays put");
        phone.listen(&id, None).unwrap();
        wait(&phone, "on again", |now| now.playing && now.seconds > paused.seconds + 0.1);

        // The song bar's seek, and a section's skip.
        phone.transport(TransportAction::Stop).unwrap();
        wait(&phone, "stopped", |now| !now.playing);
        phone.transport(TransportAction::Seek { seconds: 7.5 }).unwrap();
        wait(&phone, "sought", |now| (now.seconds - 7.5).abs() < 0.05);
        phone.step_section(-1).unwrap();
        wait(&phone, "back a section", |now| now.seconds < 7.5);
    }

    #[test]
    fn a_session_tab_loads_the_song_without_playing_and_the_next_song_replaces_it() {
        let root = tempfile::tempdir().unwrap();
        let (folders, id, folder) = library_with_a_reference(root.path());
        let order = library::running_order(&folders, &id).unwrap();
        let phone = PhoneEngine::new(folders, Output::Null);
        let entries: Vec<EntryId> = order.songs().iter().map(|row| row.entry).collect();
        let engine = phone.load_song(&id, entries[0]).unwrap();
        let now = phone.now();
        assert_eq!((now.song_in(&order), now.playing), (Some(0), false));
        assert_eq!(engine.session_folder().as_deref(), Some(folder.as_path()), "the song's own session, in the engine");
        let tracks = project::Project::state(&*engine.project).tracks.all().iter().any(|track| track.name == "Reference");
        assert!(tracks, "the session as its file has it");
        phone.load_song(&id, entries[1]).unwrap();
        assert_eq!(phone.now().song_in(&order), Some(1));
        assert!(Arc::ptr_eq(&engine, &phone.engine().unwrap()), "one engine, kept");
    }

    /// The reference proxies the bundle makes are AAC in MP4 (`afconvert`
    /// in scripts/bundle/ios.sh): media-store's AAC fixture, half a second
    /// of tone at 0.5.
    const TONE_M4A: &[u8] = include_bytes!("../../../features/project/media/media-store/tests/fixtures/tone.m4a");

    #[test]
    fn a_bundled_song_s_m4a_proxy_given_to_the_app_s_folder_is_found_there_decoded_and_heard() {
        // The bundle: the made-up library, its first song's reference
        // playing `Proxies/1.m4a` (as `library-proxies` points it), the
        // tone back to back for twenty seconds.
        let (built, app) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let bundle = Folders::in_root(built.path());
        library::give_made_up(&bundle, 20_000).unwrap();
        let folder = bundle.songs.join(library::MADE_UP[0].0);
        std::fs::create_dir_all(folder.join("Proxies")).unwrap();
        std::fs::write(folder.join("Proxies/1.m4a"), TONE_M4A).unwrap();
        let mut project = library::read_session(&folder).unwrap();
        let track = track::TrackId(9_001);
        project.apply_mut(&project::ProjectAction::Track(track::TrackAction::AddTrack { track: track::Track::new(track, "Reference") })).unwrap();
        for n in 0..40_u64 {
            let mut item = item::Item::new(item::ItemId(9_001 + n), track, "audio", n as f64 * 0.5, 0.5);
            item.data.insert("source".into(), item::KindValue::Text("Proxies/1.m4a".into()));
            project.apply_mut(&project::ProjectAction::Item(item::ItemAction::AddItem { item })).unwrap();
        }
        std::fs::write(library::session_file(&folder).unwrap(), session_text::to_text(&project)).unwrap();

        // The phone: given the bundle, plays the set from its own folder.
        let folders = Folders::in_root(app.path());
        let done = library::refresh_bundled(&folders, built.path(), "20261210-000000").unwrap();
        assert!(done.copied > 0, "{done:?}");
        let mine = folders.songs.join(library::MADE_UP[0].0);
        assert_eq!(std::fs::read(mine.join("Proxies/1.m4a")).unwrap(), TONE_M4A, "the proxy, beside the session in the app's folder");
        let id = library::setlist_named(&folders, library::MADE_UP_SET).unwrap();
        let phone = PhoneEngine::new(folders, Output::Null);
        phone.listen(&id, None).unwrap();
        wait(&phone, "playing", |now| now.playing && now.seconds > 0.2);
        let engine = phone.started().unwrap();
        assert_eq!(engine.session_folder().as_deref(), Some(mine.as_path()), "the app's copy, not the bundle's");
        let started = Instant::now();
        while engine.device_heard().unwrap().loudest() < 0.2 {
            assert!(started.elapsed() < Duration::from_secs(10), "the m4a proxy is decoded and heard");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_now_playing_bar_pauses_plays_on_and_steps_between_songs() {
        let root = tempfile::tempdir().unwrap();
        let (folders, id, _) = library_with_a_reference(root.path());
        let order = library::running_order(&folders, &id).unwrap();
        let phone = PhoneEngine::new(folders, Output::Null);
        assert!(phone.toggle().is_err(), "nothing loaded: nothing to play");
        phone.listen(&id, None).unwrap();
        wait(&phone, "playing", |now| now.playing && now.seconds > 0.2);
        phone.toggle().unwrap();
        let paused = wait(&phone, "paused", |now| !now.playing);
        phone.toggle().unwrap();
        wait(&phone, "on again", |now| now.playing && now.seconds > paused.seconds);
        phone.step_song(1).unwrap();
        let next = wait(&phone, "the next song, playing", |now| now.song_in(&order) == Some(1) && now.playing);
        assert!(next.seconds < 3.0, "from its start: {next:?}");
        phone.step_song(-1).unwrap();
        wait(&phone, "the song before", |now| now.song_in(&order) == Some(0));
    }

    #[test]
    fn back_goes_to_the_section_s_start_or_the_one_before_just_past_it_and_forward_to_the_next() {
        let starts = [0.0, 10.0, 30.0];
        assert_eq!(section_step(&starts, 15.0, -1, 60.0), 10.0);
        assert_eq!(section_step(&starts, 10.4, -1, 60.0), 0.0);
        assert_eq!(section_step(&starts, 0.2, -1, 60.0), 0.0);
        assert_eq!(section_step(&starts, 15.0, 1, 60.0), 30.0);
        assert_eq!(section_step(&starts, 31.0, 1, 60.0), 60.0, "past the last: the end");
        assert_eq!(section_step(&[], 5.0, -1, 60.0), 0.0);
    }

    /// A copy of the real show `STUDIO_IOS_RECITAL` names (its `Songs/`
    /// and `Setlists/`, as `scripts/bundle/ios.sh` bundles them: each
    /// song's `Ignition/` show folder too), or none.
    fn recital_copy() -> Option<(tempfile::TempDir, Folders)> {
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap().flatten() {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with('.') || ["Peaks", "Backups", "Media"].iter().any(|skip| name == *skip) {
                    continue;
                }
                if entry.path().is_dir() { copy(&entry.path(), &to.join(&name)) } else { std::fs::copy(entry.path(), to.join(&name)).map(drop).unwrap() }
            }
        }
        let Some(from) = std::env::var_os("STUDIO_IOS_RECITAL") else {
            eprintln!("STUDIO_IOS_RECITAL unset: no real show to play");
            return None;
        };
        let root = tempfile::tempdir().unwrap();
        let folders = Folders::in_root(root.path());
        copy(&Path::new(&from).join("Songs"), &folders.songs);
        copy(&Path::new(&from).join("Setlists"), &folders.setlists);
        Some((root, folders))
    }

    /// The phone's engine on the recital's DTLA Cinematic Intro, played
    /// from `from` seconds by its references with nothing linked, its
    /// lighting to a stage's universes: the highest byte seen within a few
    /// seconds of playing.
    fn lit_on_the_phone(folders: Folders, from: f64) -> u8 {
        let id = library::setlist_named(&folders, "JT's Senior Recital").expect("the recital's setlist");
        let order = library::running_order(&folders, &id).unwrap();
        let entry = order.songs().iter().find(|row| row.title == "DTLA Cinematic Intro").expect("DTLA Cinematic Intro in the set").entry;
        let phone = PhoneEngine::new(folders, Output::Null);
        let live = stage_3d::DmxUniverses::new();
        phone.send_lights_to(Some(Arc::new(crate::here::StageOut::new(live.clone()))));
        let engine = phone.load_song(&id, entry).unwrap();
        engine.hear(Hearing::Reference).unwrap();
        phone.transport(TransportAction::Seek { seconds: from }).unwrap();
        phone.transport(TransportAction::Play).unwrap();
        let started = Instant::now();
        let mut most = 0;
        while started.elapsed() < Duration::from_secs(4) {
            most = most.max(live.snapshot().values().flat_map(|levels| levels.iter().copied()).max().unwrap_or(0));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(phone.now().playing && phone.now().seconds > from, "it played on: {:?}", phone.now());
        let project = project::Project::state(&*engine.project);
        let lit_items = project.items.all().iter().filter(|item| item.kind == "lighting").count();
        let lit_channels: usize = live.snapshot().values().map(|levels| levels.iter().filter(|v| **v > 0).count()).sum();
        eprintln!("lighting items {lit_items}, desk columns {}, cue lists {}, lit channels now {lit_channels}, most {most}", project.show.desk.columns.len(), project.show.lists.len());
        most
    }

    /// The desktop's recital show on the phone: DTLA Cinematic Intro's
    /// programmed show (its `Ignition/Recital 2026.ignition`, which its
    /// session names) plays on the phone's own engine, standalone, and
    /// reaches the stage. A minute in (it's dark by design until ~0:42).
    /// Without its show folder (what the bundle used to leave behind) the
    /// stage stays dark.
    #[test]
    fn a_recital_song_s_light_show_plays_on_the_phone_s_stage() {
        // Without its show folder (what the bundle used to leave behind):
        // nothing to play, the stage dark. A copy of its own.
        let Some((_bare, folders)) = recital_copy() else { return };
        let song = folders.songs.join("DTLA Cinematic Intro");
        std::fs::remove_dir_all(song.join("Ignition")).unwrap();
        assert_eq!(lit_on_the_phone(folders, 60.0), 0, "no show folder: nothing to play");
        // With it: the programmed show lights the stage.
        let Some((_root, folders)) = recital_copy() else { return };
        let song = folders.songs.join("DTLA Cinematic Intro");
        assert!(song.join("Ignition/Recital 2026.ignition").is_file(), "the show's file, beside the session");
        let files = [song.join("DTLA Cinematic Intro.session"), song.join("Ignition/Recital 2026.ignition")];
        let before: Vec<Vec<u8>> = files.iter().map(|file| std::fs::read(file).unwrap()).collect();
        assert!(lit_on_the_phone(folders, 60.0) > 0, "the programmed show lights the phone's stage at 1:00");
        // Played, nothing changed: the files stay the bundle's, so a newer
        // build's show still replaces them (`library::refresh_bundled`).
        std::thread::sleep(Duration::from_secs(2));
        for (file, was) in files.iter().zip(&before) {
            assert!(std::fs::read(file).unwrap() == *was, "{} rewritten by playing it", file.display());
        }
    }

    #[test]
    fn a_play_pressed_loads_off_the_window_s_thread_and_where_the_set_is_never_waits() {
        let root = tempfile::tempdir().unwrap();
        let (folders, id, _) = library_with_a_reference(root.path());
        let order = library::running_order(&folders, &id).unwrap();
        let phone = PhoneEngine::new(folders, Output::Null);
        let started = Instant::now();
        phone.listen_soon(&id, Some(order.songs()[1].entry)).unwrap();
        let pressed = started.elapsed();
        // Asked while the song loads: the last reading, at once.
        let asked = Instant::now();
        let _ = phone.now();
        assert!(asked.elapsed() < Duration::from_millis(50), "where the set is waited {:?}", asked.elapsed());
        let now = wait(&phone, "the song pressed, playing", |now| now.playing && now.song_in(&order) == Some(1));
        assert!(now.seconds < 5.0, "{now:?}");
        assert!(pressed < Duration::from_millis(500), "the press returned after {pressed:?}");
        phone.step_song_soon(-1).unwrap();
        wait(&phone, "the song before", |now| now.song_in(&order) == Some(0));
        phone.toggle_soon().unwrap();
        wait(&phone, "paused", |now| !now.playing);
        assert!(phone.refusals().is_empty());
        let other = SetlistId("no such set".into());
        phone.listen_soon(&other, None).unwrap();
        let started = Instant::now();
        while phone.busy() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(phone.refusals().len(), 1, "the refusal kept for the window to say");
    }
}
