//! The engine in the session: a copy of the project on the carrier like
//! any window's, and the engine following it.
//!
//! The engine keeps its own document (the session folder's history), which
//! isn't on the carrier: the assembly that builds it doesn't hand it out
//! yet. So the hub holds a copy that is, and moves the difference across
//! with `session-text`'s [`changes`] (the actions between two projects,
//! as one step): the copy's changes into the engine as they arrive, the
//! engine's into the copy when it opens or imports something. When the
//! engine's own document joins the carrier, this file is a `Link` on it.

use std::sync::Arc;

use carrier::CarrierRef;
use project::{Project, ProjectRef};
use session_text::changes;
use studio_engine::{Engine, Output};
use sync::{SharedDocument, SharedDocumentRef};

use crate::link::{Arrived, Link};

/// The engine, and its copy of the project on the carrier.
pub struct Hub {
    engine: Arc<Engine>,
    copy: ProjectRef,
    link: Link,
    /// Offline, when time was last kept, and the frames owed below one.
    kept: Option<f64>,
    owed: f64,
    rendered: Vec<f32>,
}

/// The most an offline engine renders at once to catch up: a second.
const MOST_SECONDS: f64 = 1.0;

impl Hub {
    /// Put `engine` in the session through `copy` (a new, empty copy of the
    /// project), which starts as the engine's project is.
    pub fn new(engine: Arc<Engine>, copy: ProjectRef, shared: SharedDocumentRef, carrier: CarrierRef) -> Hub {
        let mut hub = Hub {
            engine,
            copy,
            link: Link::new(shared, carrier),
            kept: None,
            owed: 0.0,
            rendered: Vec::new(),
        };
        hub.engine_changed();
        hub
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    /// Take in what arrived and answer what's asked; the engine follows
    /// whatever the copy gained.
    pub fn receive(&mut self) -> Arrived {
        let arrived = self.link.take_in();
        if arrived.changed {
            self.follow();
        }
        arrived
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

    /// Now and then: say what the copy has, so anyone missing something gets it.
    pub fn heartbeat(&mut self) {
        self.link.say_version();
    }

    /// The engine's project changed under it (a session opened, text or a
    /// REAPER project imported): the copy takes the difference, as one
    /// step, and everyone gets it.
    pub fn engine_changed(&mut self) {
        let wanted = changes(&self.copy.state(), &self.engine.project.state());
        if wanted.is_empty() {
            return;
        }
        let before = self.link.shared.version();
        if let Err(why) = self.copy.execute_all(wanted) {
            tracing::error!(error = %why, "the engine's project couldn't be copied into the session");
            return;
        }
        self.link.send_since(before);
    }

    /// The engine takes what the copy gained, as one step.
    fn follow(&mut self) {
        let wanted = changes(&self.engine.project.state(), &self.copy.state());
        if wanted.is_empty() {
            return;
        }
        if let Err(why) = self.engine.project.execute_all(wanted) {
            tracing::error!(error = %why, "the engine refused the session's changes");
        }
    }

    /// Frames the hub has sent, ever.
    pub fn sent(&self) -> u64 {
        self.link.sent
    }
}
