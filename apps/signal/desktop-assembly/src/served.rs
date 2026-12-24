//! The window's control socket (`agent-socket`): what `signal mcp` attaches
//! to. Its card says `app: "Signal"`, and its one window `kind:
//! "signal-window"` ([`signal_live::WINDOW_KIND`]), so the server offers the
//! window's tools. It runs `signal_live.*` through [`Agents`] (answered on
//! the window's tick) and refuses every other action: a song's session is a
//! headless Signal's (`signal mcp --start`), not the window's.

use std::io;
use std::sync::Arc;

use actions::{Action, ActionError, Refusal, Request};
use agent_socket::{Host, Look, Serving};
use serde_json::{Value, json};

use crate::{Agents, Desktop};

/// The window as a control socket's host.
pub struct WindowHost(pub Agents);

impl Host for WindowHost {
    fn run(&self, _window: Option<usize>, request: Request) -> Result<Option<Value>, Refusal> {
        match request.action {
            Action::SignalLive(action) => self.0.ask(action).map(Some).map_err(Refusal::SignalLive),
            other => Err(Refusal::Action(ActionError::NotServed {
                name: format!(
                    "{} in Signal's window (it runs signal_live.* alone; a song's session is `signal mcp --start`'s)",
                    other.name()
                ),
            })),
        }
    }

    fn windows(&self) -> Value {
        json!([{ "window": 0, "id": "main", "name": "Signal", "kind": signal_live::WINDOW_KIND }])
    }

    fn look(&self, _window: Option<usize>, _look: Look) -> Result<Value, String> {
        Err(
            "Signal's window is drawn on its own thread alone, so it isn't pictured from here: signal_live.get_state reads what it shows"
                .to_owned(),
        )
    }
}

/// `desktop`'s control socket, served in this user's runtime folder until
/// what's given back is dropped.
///
/// # Errors
///
/// The runtime folder isn't this user's alone, or the socket couldn't be
/// made.
pub fn serve_agents(desktop: &Desktop) -> io::Result<Serving> {
    agent_socket::serve(
        Arc::new(WindowHost(desktop.agents())),
        "Signal",
        &agent_socket::runtime_path(),
        None,
    )
}
