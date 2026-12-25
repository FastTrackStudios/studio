//! What Keyflow plays through on a computer or a phone: Session's engine, playing the
//! song as Session does, with the chart on a piano beside it. The engine is
//! on a thread of its own, so the window never waits for it; it is handed
//! the song as a value and opens no session, so nothing is saved.

// Their paths said: the phone's program takes this file by a path of its own.
#[path = "player/awake.rs"]
mod awake;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use audio_session::{News, Use};
use keyflow_pages::playback::{Heard, Playback};
use keyflow_web_assembly::account::is_theirs;
use keyflow_web_assembly::recordings::{self, Wanted, media_id};
use midi_device::{MidiDevice as _, MidiDeviceAction};
use midi_ports::{Clock, MidiPorts};
use project::ProjectState;
use studio_assembly::effects::Loading;
use studio_engine::{ChartPiano, Config, Engine, Output};
use time::Seconds;
use transport::{Transport as _, TransportAction, TransportRef};

/// How long a struck note is held.
const HELD_FOR: Duration = Duration::from_millis(500);
/// How hard one is struck: a chord's loudness with no dynamic written.
const STRUCK_VELOCITY: u8 = 80;
/// How long the last notes ring after the song's end before it stops.
const RING_OUT: f64 = 1.5;
/// How often the thread looks up with nothing asked: the song's end.
const LOOK: Duration = Duration::from_millis(50);
/// How often the engine frees what it's done with.
const REPORT: Duration = Duration::from_secs(2);
/// How long after the app is back on screen the sound may still be given back.
const GIVEN_BACK: Duration = Duration::from_secs(2);
/// Why the playhead stands still.
const TAKEN: &str = "A call or another app has the sound";
/// How long a sound card asks for nothing before it's gone: longer than one
/// takes to go over to other headphones.
const GONE: Duration = Duration::from_secs(4);
/// How long a card just opened may take to ask for its first sound.
const FIRST_SOUND: Duration = Duration::from_secs(3);
/// Why nothing plays then.
const CARD_GONE: &str = "The sound card is gone: Play tries again";

/// What the window asks of the thread.
enum Ask {
    Follow {
        heard: Box<Heard>,
        /// An account's: where its recordings are brought.
        into: Option<PathBuf>,
    },
    /// A recording of the song has come: it's heard from here on.
    Came,
    Play(f64),
    Stop,
    Level(f32),
    Strike(Vec<u8>),
    #[cfg_attr(not(feature = "phone"), allow(dead_code))]
    Front(bool),
}

/// What both threads read and set.
#[derive(Default)]
struct Shared {
    /// Of the engine playing now: another one when a sound card was found.
    transport: Mutex<Option<TransportRef>>,
    /// Asked to play from here, and not playing yet.
    wanted: Mutex<Option<f64>>,
    /// Why nothing sounds, when the computer is why.
    silent: Mutex<Option<String>>,
    /// Why the piano doesn't, yet or at all.
    piano: Mutex<Option<String>>,
    /// How the song's recordings are coming, until they're all here.
    coming: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The account's songs: where their recordings are played from, and how
/// they're brought there.
pub struct Theirs {
    pub folder: PathBuf,
    pub bring: Box<dyn Fn(PathBuf, Wanted)>,
}

/// Keyflow's [`Playback`] on a computer.
pub struct EnginePlayer {
    asks: Sender<Ask>,
    shared: Arc<Shared>,
    theirs: Option<Theirs>,
    wanted: Rc<RefCell<Sent>>,
}

/// The recordings sent for last, and which sending that was.
#[derive(Default)]
struct Sent {
    files: BTreeSet<String>,
    turn: u64,
}

impl EnginePlayer {
    /// An engine on the default sound card, the chart on the piano `pack`.
    #[must_use]
    pub fn open(pack: PathBuf, theirs: Option<Theirs>) -> EnginePlayer {
        let config = Config {
            output: Output::SoundCard,
            ..playing()
        };
        EnginePlayer {
            theirs,
            ..EnginePlayer::on(config, pack)
        }
    }

    fn on(config: Config, pack: PathBuf) -> EnginePlayer {
        let shared = Arc::new(Shared::default());
        let (asks, asked) = channel();
        let theirs = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("keyflow-player".into())
            .spawn(move || run(config, &pack, &asked, &theirs));
        if let Err(why) = spawned {
            *lock(&shared.silent) = Some(format!("Nothing plays: {why}"));
        }
        EnginePlayer {
            asks,
            shared,
            theirs: None,
            wanted: Rc::default(),
        }
    }

    /// `heard`, one of the account's songs, played from where its recordings
    /// are brought on this device: that folder. Those not here yet are sent for.
    fn from_here(&self, heard: &mut Heard) -> Option<PathBuf> {
        let theirs = self.theirs.as_ref().filter(|_| is_theirs(&heard.folder.to_string_lossy()));
        // By the file, however it's named.
        let files: BTreeSet<String> = theirs
            .into_iter()
            .flat_map(|_| audio_item::sources(heard.song.items.all()))
            // One named by its whole path is no file of the account's.
            .filter(|source| !Path::new(source).is_absolute())
            .map(|source| media_id(&heard.folder.join(source)))
            .collect();
        let into = theirs.map(|theirs| theirs.folder.clone());
        if let Some(into) = &into {
            heard.folder = into.join(&heard.folder);
        }
        let turn = {
            let mut wanted = self.wanted.borrow_mut();
            if wanted.files == files {
                return into;
            }
            wanted.files.clone_from(&files);
            wanted.turn += 1;
            wanted.turn
        };
        *lock(&self.shared.coming) = None;
        if let Some(theirs) = theirs.filter(|_| !files.is_empty()) {
            let (wanted, shared, asks) = (self.wanted.clone(), self.shared.clone(), self.asks.clone());
            let wanted = Wanted {
                files: files.into_iter().collect(),
                still: Rc::new(move || wanted.borrow().turn == turn),
                tell: Rc::new(move |coming, came| {
                    *lock(&shared.coming) = coming.words();
                    if came {
                        let _ = asks.send(Ask::Came); // the thread is gone only when it couldn't start
                    }
                }),
            };
            (theirs.bring)(theirs.folder.clone(), wanted);
        }
        into
    }

    /// On a phone: the app came to the front, or went behind the others.
    #[cfg(feature = "phone")]
    pub fn front(&self, front: bool) {
        self.ask(Ask::Front(front));
    }

    fn ask(&self, ask: Ask) {
        // The thread is gone only when it couldn't start, which is said.
        let _ = self.asks.send(ask);
    }
}

/// An engine that plays a song handed to it and nothing else: no inputs, no
/// lights, no pictures of its media kept.
fn playing() -> Config {
    Config {
        inputs: 0,
        dmx: studio_engine::DmxOutput::Off,
        prepare_set: false,
        keep_beside_media: false,
        ..Config::default()
    }
}

impl Playback for EnginePlayer {
    fn follow(&self, heard: &Heard) {
        let mut heard = heard.clone();
        let into = self.from_here(&mut heard);
        self.ask(Ask::Follow {
            heard: Box::new(heard),
            into,
        });
    }

    fn play(&self, seconds: f64) {
        *lock(&self.shared.wanted) = Some(seconds.max(0.0));
        self.ask(Ask::Play(seconds.max(0.0)));
    }

    fn stop(&self) {
        *lock(&self.shared.wanted) = None;
        self.ask(Ask::Stop);
    }

    fn position(&self) -> Option<f64> {
        if let Some(from) = *lock(&self.shared.wanted) {
            return Some(from);
        }
        let transport = lock(&self.shared.transport).clone()?;
        transport.state().playing.then(|| seconds_at(&transport))
    }

    fn silent(&self) -> Option<String> {
        let shared = &self.shared;
        [&shared.silent, &shared.coming, &shared.piano]
            .into_iter()
            .find_map(|why| lock(why).clone())
    }

    fn level(&self, piano: f32) {
        self.ask(Ask::Level(piano));
    }

    fn strike(&self, pitches: &[u8]) {
        self.ask(Ask::Strike(pitches.to_vec()));
    }
}

fn seconds_at(transport: &TransportRef) -> f64 {
    let state = transport.state();
    let Seconds(seconds) = state.rate.seconds(state.position_at(transport.now()));
    seconds
}

/// Says how the loading of the piano `pack` goes, for the window to show.
fn tell_piano(pack: &Path, shared: &Arc<Shared>) -> studio_assembly::effects::TellLoading {
    let (pack, shared) = (pack.to_owned(), shared.clone());
    Arc::new(move |instrument, how| {
        if instrument != pack {
            return;
        }
        *lock(&shared.piano) = match how {
            Loading::Started => Some("The piano is loading".to_owned()),
            Loading::Done => None,
            Loading::Failed(why) => Some(format!("The piano didn't load: {why}")),
        };
    })
}

/// An engine as `config` says.
fn made(config: Config, pack: &Path, shared: &Arc<Shared>) -> Result<Engine, audio_device::DeviceError> {
    let effects = studio_assembly::built_in_effects_telling(tell_piano(pack, shared));
    let engine = studio_engine::start_with_effects(config, effects)?;
    for part in studio_assembly::engine_parts() {
        engine.register(part);
    }
    Ok(engine)
}

/// The desk at the start, on the null device where there's no sound card:
/// the page follows all the same.
fn start(config: Config, pack: &Path, shared: &Arc<Shared>) -> Option<Desk> {
    match made(config, pack, shared) {
        Ok(engine) => Some(Desk::new(engine, pack)),
        Err(why) => {
            *lock(&shared.silent) = Some(format!("No sound card: {why}"));
            let engine = with_none(config, pack, shared)?;
            Some(Desk {
                cardless: true,
                ..Desk::new(engine, pack)
            })
        }
    }
}

/// The engine on the null device.
fn with_none(config: Config, pack: &Path, shared: &Arc<Shared>) -> Option<Engine> {
    let null = Config {
        output: Output::Null,
        ..config
    };
    made(null, pack, shared)
        .inspect_err(|why| tracing::warn!(%why, "keyflow: the engine didn't start"))
        .ok()
}

/// `desk` on the sound card there is by now, taken as `wanted` says; as it
/// was while there's none.
fn on_a_card(desk: Desk, wanted: Use, config: Config, pack: &Path, shared: &Arc<Shared>) -> Desk {
    if matches!(config.output, Output::SoundCard) {
        sound(wanted);
    }
    let engine = match made(config, pack, shared) {
        Ok(engine) => engine,
        Err(why) => {
            *lock(&shared.silent) = Some(format!("No sound card: {why}"));
            return desk;
        }
    };
    *lock(&shared.silent) = None;
    // Some headphones take a second: a song sent before is late.
    let opened = Instant::now();
    while engine.device_status().frames == 0 && opened.elapsed() < FIRST_SOUND {
        std::thread::sleep(Duration::from_millis(5));
    }
    desk.moved_to(engine, pack)
}

/// `desk`, its card gone, stopped on the null device: its playhead would
/// stand still for good on the card's.
fn off_its_card(desk: Desk, config: Config, pack: &Path, shared: &Arc<Shared>) -> Desk {
    *lock(&shared.silent) = Some(CARD_GONE.to_owned());
    match with_none(config, pack, shared) {
        Some(engine) => Desk {
            cardless: true,
            ..desk.moved_to(engine, pack)
        },
        None => desk,
    }
}

/// A phone's: heard with the ring switch on silent, as any player is. Nothing
/// on a desktop.
fn sound(wanted: Use) {
    if let Err(why) = studio_assembly::audio_session().activate(wanted) {
        tracing::warn!(%why, "keyflow: the audio session wasn't set");
    }
}

/// The engine's thread: what the window asks, in order, until it's gone.
fn run(config: Config, pack: &Path, asked: &Receiver<Ask>, shared: &Arc<Shared>) {
    if !pack.is_file() {
        *lock(&shared.piano) = Some(format!("No piano: put the Salamander Grand pack at {}", pack.display()));
    }
    if matches!(config.output, Output::SoundCard) {
        sound(Use::Beside);
    }
    let Some(mut desk) = start(config, pack, shared) else {
        // Nothing plays here: said (`silent`), and never shown as playing.
        while asked.recv().is_ok() {
            *lock(&shared.wanted) = None;
        }
        return;
    };
    let show = |desk: &Desk| *lock(&shared.transport) = Some(desk.engine.transport.clone());
    show(&desk);
    loop {
        match asked.recv_timeout(desk.due()) {
            Ok(ask) => {
                let wanted = match ask {
                    Ask::Play(_) => Some(Use::Playing),
                    Ask::Strike(_) => Some(Use::Beside),
                    _ => None,
                };
                if let (true, Some(wanted)) = (desk.cardless, wanted) {
                    desk = on_a_card(desk, wanted, config, pack, shared);
                    show(&desk);
                }
                desk.answer(ask, shared);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        desk.look(shared);
        if desk.lost_its_card(Instant::now()) {
            desk = off_its_card(desk, config, pack, shared);
            show(&desk);
        }
    }
}

/// `song`, an account's in `folder`, with each recording named by the file it
/// is on this device, under `into`; one that isn't here yet as no file is: a
/// name the engine hasn't found, it leaves alone for some seconds.
fn as_far_as_here(song: &ProjectState, folder: &Path, into: &Path) -> ProjectState {
    let song_folder = folder.strip_prefix(into).unwrap_or(folder);
    let named = |source: &str| {
        if Path::new(source).is_absolute() {
            return None;
        }
        let file = recordings::here(into, &media_id(&song_folder.join(source)));
        Some(file.map_or_else(|| format!("{source} (coming)"), |file| file.to_string_lossy().into_owned()))
    };
    let actions = audio_item::sources_changed(song.items.all(), named);
    let actions: Vec<project::ProjectAction> = actions.into_iter().map(Into::into).collect();
    song.apply_all(&actions).unwrap_or_else(|why| {
        tracing::warn!(%why, "keyflow: a song's recordings aren't heard");
        song.clone()
    })
}

/// Whether `song` is mixed with plug-ins of others' making.
fn has_plugins(song: &ProjectState) -> bool {
    let layers = song.effects.chains().iter().flat_map(|owned| &owned.chain.lanes);
    layers
        .flat_map(|layer| &layer.blocks)
        .any(|block| matches!(block.kind, signal::BlockKind::Plugin(_)))
}

/// Where this computer's plug-ins are, as every app of the family looks.
fn plugin_folders() -> Vec<PathBuf> {
    let platform = studio_config::Platform {
        config_dir: dirs::config_dir(),
        data_dir: dirs::data_dir(),
        home_dir: dirs::home_dir(),
    };
    let read = |file: &Path| match std::fs::read_to_string(file) {
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        read => read.map(Some),
    };
    match studio_config::load(&|name| std::env::var(name).ok(), &platform, &read) {
        Ok(config) => config.plugin_folders,
        Err(why) => {
            tracing::warn!(%why, "keyflow: the plug-in folders couldn't be read");
            Vec::new()
        }
    }
}

/// The engine, and what it was last told.
struct Desk {
    engine: Engine,
    /// The keyboard struck notes come in on.
    keys: Option<Arc<MidiPorts>>,
    piano: ChartPiano,
    /// The notes struck and still held, and until when.
    struck: Vec<u8>,
    until: Instant,
    /// Where the song ends, unless it goes round.
    ends: Option<f64>,
    /// Whether plug-ins are hosted: from the first song that has any.
    hosting: bool,
    reported: Instant,
    awake: awake::Awake,
    /// Where the song goes on from if the sound is given back.
    held: Option<f64>,
    /// When the app was back on screen with the sound still taken.
    seen: Option<Instant>,
    /// The song followed last.
    heard: Option<Heard>,
    /// Whether it's on the null device: there was no sound card, or it's
    /// gone.
    cardless: bool,
    pulse: Pulse,
    /// Where the song's recordings are brought, when it's an account's.
    into: Option<PathBuf>,
}

/// The frames a device has asked for, as last seen to grow.
struct Pulse {
    frames: u64,
    grew: Instant,
}

impl Pulse {
    /// Whether it has asked for none for [`GONE`], as of `now`.
    fn stopped(&mut self, frames: u64, now: Instant) -> bool {
        if frames != self.frames {
            *self = Pulse { frames, grew: now };
        }
        now.saturating_duration_since(self.grew) >= GONE
    }
}

impl Desk {
    fn new(engine: Engine, pack: &Path) -> Desk {
        // Its keyboard only: the computer's own are heard by the window.
        let keys = MidiPorts::stepped("Keyflow piano", Clock::monotonic())
            .inspect_err(|why| tracing::warn!(%why, "keyflow: notes written aren't struck: MIDI didn't open"))
            .ok()
            .map(Arc::new);
        if let Some(keys) = &keys {
            engine.open_midi(keys.clone());
        }
        // Slower or faster, the recordings keep their pitch.
        engine.keep_pitch(true);
        let piano = ChartPiano {
            keyboard: true,
            ..ChartPiano::new(pack.to_string_lossy())
        };
        // Loaded from the start: a first chart is written with it sounding.
        engine.play_chart(Some(piano.clone()));
        Desk {
            engine,
            keys,
            piano,
            struck: Vec::new(),
            until: Instant::now(),
            ends: None,
            hosting: false,
            reported: Instant::now(),
            awake: awake::Awake::new(),
            held: None,
            seen: None,
            heard: None,
            cardless: false,
            into: None,
            pulse: Pulse {
                frames: 0,
                grew: Instant::now(),
            },
        }
    }

    /// The same song at the same level, stopped, on `engine`.
    fn moved_to(self, engine: Engine, pack: &Path) -> Desk {
        let Desk { piano, heard, into, .. } = self;
        let mut next = Desk::new(engine, pack);
        next.piano = piano;
        next.into = into;
        match heard {
            Some(heard) => next.follow(heard),
            None => next.engine.play_chart(Some(next.piano.clone())),
        }
        next
    }

    /// How long until there's something to do unasked.
    fn due(&self) -> Duration {
        if self.struck.is_empty() {
            LOOK
        } else {
            self.until.saturating_duration_since(Instant::now()).min(LOOK)
        }
    }

    fn told(&self, action: TransportAction) {
        // Refused only for what is so already: stopping what's stopped.
        if let Err(why) = self.engine.transport.execute(action) {
            tracing::debug!(%why, "keyflow: the transport refused");
        }
    }

    fn answer(&mut self, ask: Ask, shared: &Shared) {
        match ask {
            Ask::Follow { heard, into } => {
                self.into = into;
                self.follow(*heard);
            }
            Ask::Came => {
                if let Some(heard) = self.heard.clone() {
                    self.follow(heard);
                }
            }
            Ask::Play(from) => {
                // Stopped, or sent elsewhere, before it came to this.
                if *lock(&shared.wanted) != Some(from) {
                    return;
                }
                self.let_be(shared);
                self.play(from);
                // There from the block that takes it, a few milliseconds on.
                let transport = &self.engine.transport;
                let there = || transport.state().playing && (from..from + 1.0).contains(&(seconds_at(transport) + 1e-3));
                let asked = Instant::now();
                while !there() && asked.elapsed() < Duration::from_millis(500) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                let mut wanted = lock(&shared.wanted);
                // Unless another place, or none, was asked since.
                if *wanted == Some(from) {
                    *wanted = None;
                }
            }
            Ask::Stop => {
                self.let_be(shared);
                self.told(TransportAction::Stop);
            }
            Ask::Level(level) => self.level(level),
            Ask::Strike(pitches) => {
                if self.awake.is_away() {
                    self.give_up(shared);
                }
                self.strike(pitches);
            }
            Ask::Front(front) => {
                self.seen = front.then(Instant::now);
                self.awake.front(front, &self.engine);
            }
        }
    }

    /// What the system did with the sound: a song playing stands still where
    /// it was taken, and goes on from there or stops there.
    fn news(&mut self, news: News, shared: &Shared) {
        match news {
            News::Taken => {
                self.seen = None;
                let transport = &self.engine.transport;
                if transport.state().playing && self.held.is_none() {
                    let at = seconds_at(transport);
                    self.held = Some(at);
                    *lock(&shared.wanted) = Some(at);
                    *lock(&shared.silent) = Some(TAKEN.to_owned());
                    self.told(TransportAction::Stop);
                }
                self.awake.taken(&self.engine);
            }
            News::GivenBack { resume: true } => match self.held {
                Some(at) => self.answer(Ask::Play(at), shared),
                None => self.awake.given_back(&self.engine),
            },
            News::GivenBack { resume: false } => {
                // Taken and back between two looks: stopped all the same.
                if !self.awake.is_away() {
                    self.news(News::Taken, shared);
                }
                self.give_up(shared);
            }
        }
    }

    /// The song isn't to go on by itself: it's stopped where it was held.
    fn give_up(&mut self, shared: &Shared) {
        let mut wanted = lock(&shared.wanted);
        if self.held.is_some() && *wanted == self.held {
            *wanted = None;
        }
        drop(wanted);
        self.let_be(shared);
        self.awake.given_back(&self.engine);
    }

    /// Nothing waits for the sound any more.
    fn let_be(&mut self, shared: &Shared) {
        self.seen = None;
        if self.held.take().is_some() {
            *lock(&shared.silent) = None;
        }
    }

    fn play(&mut self, from: f64) {
        self.let_go();
        if cfg!(target_os = "ios") {
            self.awake.play(&self.engine);
        }
        self.told(TransportAction::Seek { seconds: from });
        self.told(TransportAction::Play);
    }

    fn level(&mut self, level: f32) {
        self.piano.gain = f64::from(level.clamp(0.0, 1.0));
        self.piano.muted = level <= 0.0;
        self.engine.play_chart(Some(self.piano.clone()));
    }

    fn follow(&mut self, heard: Heard) {
        // The plug-ins its mix is made with, looked for when a song has some.
        // A phone hosts none: they pass its sound through.
        if !self.hosting && !cfg!(target_os = "ios") && has_plugins(&heard.song) {
            self.hosting = true;
            self.engine.host_plugins(plugin_folders());
        }
        let mut song = chart_playback::played_only(&heard.song);
        if let Some(into) = &self.into {
            song = Cow::Owned(as_far_as_here(&song, &heard.folder, into));
        }
        if let Err(why) = self.engine.play_project(&song, &heard.folder) {
            tracing::warn!(%why, "keyflow: the song isn't played");
            return;
        }
        self.piano.plays = heard.plays;
        self.engine.play_chart(Some(self.piano.clone()));
        self.told(TransportAction::SetPlayRate { rate: heard.speed });
        self.engine.click_only_between(
            heard
                .count_in
                .filter(|_| !heard.click)
                .map(|(from, to)| (Seconds(from), Seconds(to))),
        );
        // The song's own click counts it in; pressed, the metronome clicks too.
        let counts = heard.count_in.is_some() && !self.engine.song_has_a_click();
        self.told(TransportAction::SetMetronome { on: heard.click || counts });
        if let Some((start, end)) = heard.looped {
            self.told(TransportAction::SetLoopRange { start, end });
        }
        self.told(TransportAction::SetLooping {
            on: heard.looped.is_some(),
        });
        self.ends = heard.looped.is_none().then_some(heard.ends);
        self.heard = Some(heard);
    }

    /// `pitches` heard together for a moment, in place of the last; nothing
    /// while the song plays.
    fn strike(&mut self, pitches: Vec<u8>) {
        self.let_go();
        if self.engine.transport.state().playing {
            return;
        }
        for note in &pitches {
            self.key(*note, true);
        }
        self.struck = pitches;
        self.until = Instant::now() + HELD_FOR;
    }

    fn let_go(&mut self) {
        for note in std::mem::take(&mut self.struck) {
            self.key(note, false);
        }
    }

    fn key(&self, note: u8, on: bool) {
        let Some(keys) = &self.keys else { return };
        let action = MidiDeviceAction::VirtualNote {
            note,
            velocity: STRUCK_VELOCITY,
            channel: 1,
            on,
        };
        if let Err(why) = keys.execute(action) {
            tracing::debug!(%why, "keyflow: a note wasn't struck");
        }
    }

    /// Whether it's on a card that asks for nothing any more: one there is
    /// asks all the time, whether a song plays or not. A phone's sound comes
    /// and goes with its calls, which are told.
    fn lost_its_card(&mut self, now: Instant) -> bool {
        let stopped = self.pulse.stopped(self.engine.device_status().frames, now);
        stopped && !self.cardless && !cfg!(target_os = "ios")
    }

    fn look(&mut self, shared: &Shared) {
        if !self.struck.is_empty() && Instant::now() >= self.until {
            self.let_go();
        }
        let transport = &self.engine.transport;
        if self
            .ends
            .is_some_and(|ends| transport.state().playing && seconds_at(transport) >= ends + RING_OUT)
        {
            self.told(TransportAction::Stop);
        }
        if self.reported.elapsed() >= REPORT {
            self.reported = Instant::now();
            self.engine.report();
        }
        if let Some(news) = studio_assembly::audio_session().news() {
            self.news(news, shared);
        }
        if self.awake.is_away() && self.seen.is_some_and(|seen| seen.elapsed() >= GIVEN_BACK) {
            self.give_up(shared);
        }
        if cfg!(target_os = "ios") {
            self.awake.look(&self.engine);
        }
    }
}

#[cfg(test)]
#[path = "player/tests.rs"]
mod tests;
