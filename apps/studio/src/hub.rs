//! The engine in the session: its own document (the session folder's
//! history) is a copy on the carrier like any window's. What arrives is
//! taken into it, so the engine plays it and the history keeps it; what the
//! engine is told directly (the command line, HTTP, MCP) goes out to every
//! window on the next frame.

use std::sync::Arc;

use carrier::CarrierRef;
use studio_engine::{Engine, Output};
use sync::{SharedDocument, Version};

use session_link::link::{Arrived, Link};

/// The most an offline engine renders at once to catch up: a second.
const MOST_SECONDS: f64 = 1.0;

/// The engine, on the carrier.
pub struct Hub {
    engine: Arc<Engine>,
    link: Link,
    /// What the others have been sent of the engine's document.
    announced: Version,
    /// Offline, when time was last kept, and the frames owed below one.
    kept: Option<f64>,
    owed: f64,
    rendered: Vec<f32>,
}

impl Hub {
    /// Every strip's levels: the engine's meters, read at the window's pace.
    pub fn levels(&self) -> studio_engine::Meters {
        self.engine.levels()
    }

    /// Put `engine`'s document in the session, over `carrier`.
    pub fn new(engine: Arc<Engine>, carrier: CarrierRef) -> Hub {
        let shared = engine.shared();
        let announced = shared.version();
        Hub {
            engine,
            link: Link::new(shared, carrier),
            announced,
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
    pub fn receive(&mut self) -> Arrived {
        self.announce();
        let arrived = self.link.take_in();
        // What arrived came from the others: nobody needs it again.
        self.announced = self.link.shared.version();
        arrived
    }

    /// Everyone gets what the engine's document gained that they weren't
    /// sent: an edit through the command line, HTTP or MCP, a folder opened.
    pub fn announce(&mut self) {
        let now = self.link.shared.version();
        if now != self.announced {
            self.link.send_since(std::mem::replace(&mut self.announced, now));
        }
    }

    /// Now and then: say what the engine has, so anyone missing something gets it.
    pub fn heartbeat(&mut self) {
        self.link.say_version();
    }

    /// Frames the hub has sent, ever.
    pub fn sent(&self) -> u64 {
        self.link.sent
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
        let seconds = ((now_ms - last) / 1_000.0).clamp(0.0, MOST_SECONDS);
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
