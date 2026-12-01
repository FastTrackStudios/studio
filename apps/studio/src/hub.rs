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

/// The engine, on the carrier.
pub struct Hub {
    engine: Arc<Engine>,
    host: Host,
    /// Offline, when time was last kept, and the frames owed below one.
    kept: Option<f64>,
    owed: f64,
    rendered: Vec<f32>,
    /// How many seconds the offline engine renders for each second of the
    /// clock: 1, or more where a showcase speeds a recording up.
    speed: f64,
    /// Every track's name when last looked: a rename since recolours it.
    names: Vec<(track::TrackId, String)>,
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
        }
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    /// Send what the engine was told since the last look, then take in what
    /// arrived and answer what's asked.
    pub fn receive(&mut self, now_ms: f64) -> Arrived {
        self.host.announce();
        let arrived = self.host.receive(now_ms);
        if arrived.changed {
            self.recolour();
        }
        arrived
    }

    /// Tracks renamed since the last look take their name's colour (the
    /// engine's rule); everyone gets it on the next announce.
    fn recolour(&mut self) {
        let now = studio_engine::colours::names(&self.engine.project.state());
        if now == self.names {
            return;
        }
        if let Err(why) = self.engine.recolour_renamed(&self.names) {
            tracing::warn!(error = %why, "renamed tracks weren't recoloured");
        }
        self.names = studio_engine::colours::names(&self.engine.project.state());
        // Sent now, with what made it, not on the next look.
        self.host.announce();
    }

    /// Everyone gets what the engine's document gained that they weren't
    /// sent: an edit through the command line, HTTP or MCP, a folder opened.
    pub fn announce(&mut self) {
        self.host.announce();
    }

    /// Now and then: say what the engine has, so anyone missing something
    /// gets it, and forget whoever has gone quiet.
    pub fn heartbeat(&mut self, now_ms: f64) {
        self.host.heartbeat(now_ms);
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
