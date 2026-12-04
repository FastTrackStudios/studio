//! The engine in the session: its own document (the session folder's
//! history) is a copy on the carrier like any window's, through the
//! engine's own session host (`session-host`, the one its dispatch serves
//! `session.*`, `sync.*` and `connection.*` through). What arrives is taken
//! into it, so the engine plays it and the history keeps it; what the
//! engine is told directly (the command line, HTTP, MCP) goes out to every
//! window on the next frame.

use std::sync::Arc;

use project::Project as _;

use carrier::{CarrierRef, Connection, Invite};
use studio_engine::SessionHost as Host;
use session_link::link::Arrived;
use studio_engine::{Engine, Output};

/// The most an offline engine renders at once to catch up: a second.
const MOST_SECONDS: f64 = 1.0;

/// How often the engine's own thread takes in what arrived (when the hub
/// receives apart): well under a frame at 240 Hz.
const APART_EVERY: std::time::Duration = std::time::Duration::from_millis(2);

/// How often the engine's own thread says what the engine has (a window's
/// frames do it every 120, half a second at 240 Hz).
const HEARTBEAT_EVERY_MS: f64 = 500.0;

/// The engine, on the carrier.
pub struct Hub {
    engine: Arc<Engine>,
    host: Host,
    /// The thread taking in what arrives for the engine, when it's apart
    /// from the window's frames ([`Hub::receive_apart`]).
    apart: Option<Apart>,
    /// Offline, when time was last kept, and the frames owed below one.
    kept: Option<f64>,
    owed: f64,
    rendered: Vec<f32>,
    /// How many seconds the offline engine renders for each second of the
    /// clock: 1, or more where a showcase speeds a recording up.
    speed: f64,
    /// Every track's name when last looked: a rename since recolours it.
    names: Vec<(track::TrackId, String)>,
    /// Signal Live on this engine: started at launch (`studio signal`) or
    /// when its screenset is first shown, the same for every window.
    signal_live: crate::signal_live::Rig,
}

impl Hub {
    /// Every strip's levels: the engine's meters, read at the window's pace.
    pub fn levels(&self) -> studio_engine::Meters {
        self.engine.levels()
    }

    /// Put `engine`'s document in the session at `invite`, over `carrier`
    /// (one the app made).
    pub fn new(engine: Arc<Engine>, carrier: CarrierRef, invite: Invite) -> Hub {
        let host = engine.session_host();
        host.attach(carrier, Connection::Joined { invite });
        Hub::on(engine, host)
    }

    /// The engine on its own host as it is: alone, or sharing or joined by
    /// its own `connection.*` actions.
    pub fn alone(engine: Arc<Engine>) -> Hub {
        let host = engine.session_host();
        Hub::on(engine, host)
    }

    fn on(engine: Arc<Engine>, host: Host) -> Hub {
        let names = studio_engine::colours::names(&engine.project.state());
        Hub {
            speed: 1.0,
            names,
            engine,
            host,
            kept: None,
            owed: 0.0,
            rendered: Vec::new(),
            apart: None,
            signal_live: crate::signal_live::Rig::default(),
        }
    }

    /// Start Signal Live as `plan` says when it's first asked for (instead
    /// of the defaults: the starter profile's name, the setup's input).
    pub fn plan_signal_live(&mut self, plan: crate::signal_live::Plan) {
        self.signal_live = crate::signal_live::Rig::planned(plan);
    }

    /// Signal Live on this engine, started now if it wasn't.
    ///
    /// # Errors
    ///
    /// Why it didn't start (said once, not tried again).
    pub fn signal_live(&mut self) -> Result<crate::signal_live::Started, String> {
        self.signal_live.started(&self.engine)
    }

    /// Signal Live on `track`, whose Signal fx holds a profile already;
    /// none when it holds no rig the engine has made.
    pub fn signal_live_on(&mut self, track: track::TrackId) -> Option<crate::signal_live::Started> {
        self.signal_live.on_track(&self.engine, track)
    }

    /// Take in what arrives for the engine on a thread of its own from now
    /// on, at `now_ms`'s time, not in the window's frames: a change taken
    /// in makes the engine read the whole project and describe its graph
    /// again (hundreds of milliseconds on a big session), which a frame
    /// can't wait for. [`Hub::receive`] then only looks. For a window on a
    /// real clock; a scripted one (a bench, a showcase) keeps receiving in
    /// its frames, on its own time.
    pub fn receive_apart(&mut self, now_ms: fn() -> f64) {
        if self.apart.is_some() {
            return;
        }
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let folder = Arc::new(std::sync::Mutex::new(self.engine.session_folder()));
        let (engine, host, names, stopping, folder_now) = (self.engine.clone(), self.host.clone(), self.names.clone(), stop.clone(), folder.clone());
        let thread = std::thread::Builder::new()
            .name("engine-receive".into())
            .spawn(move || {
                let (mut names, mut beat) = (names, f64::NEG_INFINITY);
                while !stopping.load(std::sync::atomic::Ordering::Acquire) {
                    let now = now_ms();
                    host.announce();
                    if host.receive(now).changed {
                        recolour(&engine, &host, &mut names);
                    }
                    if now - beat >= HEARTBEAT_EVERY_MS {
                        beat = now;
                        host.heartbeat(now);
                    }
                    // The folder, looked up here: the session's lock is held
                    // while a change is read, and a frame mustn't wait for it.
                    *folder_now.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = engine.session_folder();
                    std::thread::park_timeout(APART_EVERY);
                }
            })
            .ok();
        self.apart = thread.map(|thread| Apart { stop, folder, thread: Some(thread) });
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    /// Send what the engine was told since the last look, then take in what
    /// arrived and answer what's asked.
    /// Nothing while the engine receives apart: its thread does it.
    pub fn receive(&mut self, now_ms: f64) -> Arrived {
        if self.apart.is_some() {
            return Arrived::default();
        }
        self.host.announce();
        let arrived = self.host.receive(now_ms);
        if arrived.changed {
            recolour(&self.engine, &self.host, &mut self.names);
        }
        arrived
    }

    /// Everyone gets what the engine's document gained that they weren't
    /// sent: an edit through the command line, HTTP or MCP, a folder opened.
    pub fn announce(&mut self) {
        self.host.announce();
    }

    /// Now and then: say what the engine has, so anyone missing something
    /// gets it, and forget whoever has gone quiet. Its own thread does it
    /// while it receives apart.
    pub fn heartbeat(&mut self, now_ms: f64) {
        if self.apart.is_none() {
            self.host.heartbeat(now_ms);
        }
    }

    /// The engine's session folder, if one is open: as its thread last saw
    /// it while it receives apart (never waiting on the session's lock).
    pub fn session_folder(&self) -> Option<std::path::PathBuf> {
        match &self.apart {
            Some(apart) => apart.folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            None => self.engine.session_folder(),
        }
    }

    /// Render `speed` seconds for each second of the clock from now on
    /// (offline only): a showcase records four passes in a second's clip.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.max(0.0);
    }

    /// Frames the hub has sent, ever.
    pub fn sent(&self) -> u64 {
        self.host.sent()
    }

    /// An engine with no sound card renders only when asked. So that time
    /// passes for it as for a sound card (the playhead moves, the meters
    /// read), render what the clock says is due, at `now_ms`. Nothing for
    /// an engine on a sound card, or the first time.
    pub fn keep_time(&mut self, now_ms: f64) {
        if self.engine.config.output != Output::Offline {
            return;
        }
        let Some(last) = self.kept.replace(now_ms) else { return };
        let seconds = ((now_ms - last) / 1_000.0 * self.speed).clamp(0.0, MOST_SECONDS * self.speed.max(1.0));
        self.owed += seconds * f64::from(self.engine.config.rate.hz());
        let frames = self.owed.floor();
        self.owed -= frames;
        if frames >= 1.0
            && let Err(why) = self.engine.render_into(frames as u64, &mut self.rendered)
        {
            tracing::warn!(error = %why, "the offline engine didn't render");
        }
    }
}

/// Tracks renamed since `names` was taken get their name's colour (the
/// engine's rule), sent at once with what made it.
fn recolour(engine: &Engine, host: &Host, names: &mut Vec<(track::TrackId, String)>) {
    let now = studio_engine::colours::names(&engine.project.state());
    if now == *names {
        return;
    }
    if let Err(why) = engine.recolour_renamed(names) {
        tracing::warn!(error = %why, "renamed tracks weren't recoloured");
    }
    *names = studio_engine::colours::names(&engine.project.state());
    host.announce();
}

/// The engine's receiving thread, stopped when the hub goes.
struct Apart {
    stop: Arc<std::sync::atomic::AtomicBool>,
    /// The session folder, as the thread last saw it.
    folder: Arc<std::sync::Mutex<Option<std::path::PathBuf>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Apart {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}
