//! Agents driving the window (`signal_live.*`, docs/signal/mcp.md): asked
//! on their own threads (a control socket's), answered on the window's.
//! [`Agents`] is the asking side, `Send + Sync`; the window's tick
//! ([`crate::Desktop`]'s `SignalHost::tick`, every 50 ms) takes what was
//! asked and answers it, so nothing of the window (its `RefCell`, its `Rc`)
//! leaves its thread and the real-time thread is never touched.

use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::time::Duration;

use serde_json::Value;
use signal_live::{LiveAction, LiveError};

/// How long an agent waits for the window's answer: a few of its ticks and
/// a Load (the sound card opening) with room to spare.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(10);

/// An action asked, and where its answer goes.
pub(crate) struct Ask {
    pub(crate) action: LiveAction,
    pub(crate) answer: SyncSender<Result<Value, LiveError>>,
}

/// The window, asked from another thread.
#[derive(Clone)]
pub struct Agents {
    to: Sender<Ask>,
}

impl Agents {
    /// The asking side and the window's.
    pub(crate) fn new() -> (Agents, Receiver<Ask>) {
        let (to, from) = mpsc::channel();
        (Agents { to }, from)
    }

    /// `action` done by the window, and its answer.
    ///
    /// # Errors
    ///
    /// The action's refusal, or [`LiveError::WindowBusy`] when the window
    /// is gone or didn't answer within [`ANSWER_WITHIN`].
    pub fn ask(&self, action: LiveAction) -> Result<Value, LiveError> {
        let (answer, answered) = mpsc::sync_channel(1);
        self.to.send(Ask { action, answer }).map_err(|_| LiveError::WindowBusy)?;
        answered.recv_timeout(ANSWER_WITHIN).map_err(|_| LiveError::WindowBusy)?
    }
}
